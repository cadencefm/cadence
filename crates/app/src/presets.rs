//! Deterministic built-in synthetic Factory Sub-Graph Presets (`AssetRootKind::Factory`)
//! and `--empty` Starter Rig composers (`StarterRigKind`).
//!
//! Zero external filesystem or sample dependencies: every preset validates, serializes,
//! and compiles cleanly for immediate live preview in the Browser (`g -> s`) and
//! one-keystroke starter rig creation.

use crate::authoring::plan_cord_plug;
use crate::host_io::{AssetRootKind, SubgraphPresetEntry};
use crate::radial::StarterRigKind;
use anyhow::{Context, Result};
use cadence_core::graph::{
    BusSpec, ClusterEndpoint, CombineMode, EventRoute, GroupScope, InPort, NodeBody, NodeId,
    NoteSpan, NotesSpec, OutPort, PitchSpec, Project, ProjectGraph, SafeTag, SplitSpec,
    SubgraphPreset, WireCurve, WirePayload,
};
use cadence_core::mixer::{ChorusPatch, ReverbPatch};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor, NoiseModule,
    PitchTracking, SamplerModule, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::OnceLock;

const STARTER_KICK_MIDI: u8 = 36;
const STARTER_SNARE_MIDI: u8 = 38;
const STARTER_HAT_MIDI: u8 = 42;

/// Deterministic built-in synthetic Factory Sub-Graph Presets (`AssetRootKind::Factory`).
pub fn factory_subgraph_presets() -> Vec<SubgraphPresetEntry> {
    static FACTORY_PRESETS: OnceLock<Vec<SubgraphPresetEntry>> = OnceLock::new();
    FACTORY_PRESETS
        .get_or_init(|| {
            vec![
                build_factory_synth_voice(),
                build_factory_sampler_voice(),
                build_factory_percussion_kit(),
                build_factory_acid_line(),
                build_factory_pad_texture(),
            ]
        })
        .clone()
}

/// Merge built-in [`factory_subgraph_presets`] into a discovered preset catalog,
/// preserving Project/User overrides when a preset with the same name already exists.
pub(crate) fn merge_factory_subgraph_presets(out: &mut Vec<SubgraphPresetEntry>) {
    let existing_names: BTreeSet<String> = out
        .iter()
        .map(|entry| entry.name.to_ascii_lowercase())
        .collect();
    for entry in factory_subgraph_presets() {
        if !existing_names.contains(&entry.name.to_ascii_lowercase()) {
            out.push(entry);
        }
    }
}

/// Return the canonical [`SubgraphPreset`] backing a [`StarterRigKind`].
pub fn starter_rig_preset(kind: StarterRigKind) -> SubgraphPreset {
    match kind {
        StarterRigKind::SynthVoice => build_factory_synth_voice().preset,
        StarterRigKind::SamplerVoice => build_factory_sampler_voice().preset,
        StarterRigKind::PercussionKit => build_factory_percussion_kit().preset,
    }
}

/// Human-readable display label for a [`StarterRigKind`].
#[inline]
pub const fn starter_rig_label(kind: StarterRigKind) -> &'static str {
    match kind {
        StarterRigKind::SynthVoice => "Synth Voice",
        StarterRigKind::SamplerVoice => "Sampler Voice",
        StarterRigKind::PercussionKit => "Percussion Kit",
    }
}

/// Insert a musical starter `Notes` phrase + [`starter_rig_preset`] into `project`,
/// activating the phrase in `section_id` and wiring the rig output into `Master Out`.
pub fn insert_starter_rig_into_project(
    project: &mut Project,
    section_id: NodeId,
    kind: StarterRigKind,
) -> Result<NodeId> {
    let master = project
        .graph
        .master_bus_id()
        .context("Master bus missing")?;
    let (phrase_name, events) = match kind {
        StarterRigKind::SynthVoice => (
            "Synth Notes",
            vec![
                NoteSpan::at_step(0, PitchSpec::Midi(48)),
                NoteSpan::at_step(4, PitchSpec::Midi(55)),
                NoteSpan::at_step(8, PitchSpec::Midi(51)),
                NoteSpan::at_step(12, PitchSpec::Midi(53)),
            ],
        ),
        StarterRigKind::SamplerVoice => (
            "Sampler Notes",
            vec![
                NoteSpan::at_step(0, PitchSpec::Midi(60)),
                NoteSpan::at_step(8, PitchSpec::Midi(60)),
            ],
        ),
        StarterRigKind::PercussionKit => (
            "Kit Pattern",
            vec![
                NoteSpan::at_step(0, PitchSpec::Midi(STARTER_KICK_MIDI)),
                NoteSpan::at_step(4, PitchSpec::Midi(STARTER_SNARE_MIDI)),
                NoteSpan::at_step(8, PitchSpec::Midi(STARTER_KICK_MIDI)),
                NoteSpan::at_step(12, PitchSpec::Midi(STARTER_SNARE_MIDI)),
                NoteSpan::at_step(2, PitchSpec::Midi(STARTER_HAT_MIDI)),
                NoteSpan::at_step(6, PitchSpec::Midi(STARTER_HAT_MIDI)),
                NoteSpan::at_step(10, PitchSpec::Midi(STARTER_HAT_MIDI)),
                NoteSpan::at_step(14, PitchSpec::Midi(STARTER_HAT_MIDI)),
            ],
        ),
    };

    let notes = project.graph.insert_node(
        phrase_name,
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events,
            ..NotesSpec::default()
        }),
    )?;
    if project
        .graph
        .node(section_id)
        .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
    {
        project.graph.connect_wire(
            (section_id, OutPort::Activate),
            (notes, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )?;
    }

    let mut preset = starter_rig_preset(kind);
    let gids: Vec<_> = preset.graph.groups().keys().copied().collect();
    for gid in gids {
        if let Some(grp) = preset.graph.group_mut(gid) {
            grp.folded = false;
        }
    }
    let ins = project.graph.insert_preset(&preset)?;
    let entry_node = ins
        .entry_port
        .map(|(nid, _)| nid)
        .or_else(|| ins.node_map.values().next().copied())
        .context("Starter rig preset has no entry node")?;

    for act in plan_cord_plug(
        project,
        (notes, OutPort::Out),
        ClusterEndpoint::Node(entry_node),
        None,
    )? {
        if let crate::action::Action::ConnectWire { from, to, payload } = act {
            project.graph.connect_wire(from, to, payload)?;
        }
    }

    if let Some(exit_src) = ins.exit_port {
        project.graph.connect_wire(
            exit_src,
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }

    Ok(match kind {
        StarterRigKind::SynthVoice => notes,
        StarterRigKind::SamplerVoice | StarterRigKind::PercussionKit => entry_node,
    })
}

fn mod_wire(amount: f32) -> WirePayload {
    WirePayload::Signal {
        mode: CombineMode::Add,
        amount,
        range: None,
        curve: WireCurve::Linear,
    }
}

fn build_factory_synth_voice() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let vco = g
        .insert_node(
            "Synth VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                unison_voices: 3,
                unison_detune_cents: 10.0,
                unison_width: 0.65,
                level: 0.72,
                ..VcoModule::default()
            }),
        )
        .expect("factory synth vco");
    let flt = g
        .insert_node(
            "Synth Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_800.0,
                resonance: 0.25,
                drive: 0.10,
                ..FilterModule::default()
            }),
        )
        .expect("factory synth filter");
    let env = g
        .insert_node(
            "Synth Env",
            NodeBody::Env(EnvModule {
                attack_ms: 6.0,
                decay_ms: 240.0,
                sustain: 0.65,
                release_ms: 220.0,
                ..EnvModule::default()
            }),
        )
        .expect("factory synth env");
    let vca = g
        .insert_node("Synth VCA", NodeBody::Vca(VcaModule::default()))
        .expect("factory synth vca");

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (flt, InPort::Param(FilterModule::PARAM_CUTOFF)),
        mod_wire(0.30),
    )
    .expect("env -> cutoff");

    let members = BTreeSet::from([vco, flt, env, vca]);
    let gid = g
        .create_group("Synth Voice", GroupScope::poly_default(), members.clone())
        .expect("factory synth group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(
        gid,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    )
    .expect("pin cutoff");
    g.pin_group_macro(
        gid,
        Some(SafeTag::R),
        "Resonance",
        flt,
        FilterModule::PARAM_RESONANCE,
    )
    .expect("pin res");
    g.pin_group_macro(gid, Some(SafeTag::D), "Decay", env, EnvModule::PARAM_DECAY)
        .expect("pin decay");

    let mut preset = SubgraphPreset::extract(&g, "Synth Voice", Some("Synth".into()), &members)
        .expect("extract Synth Voice");
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((vca, OutPort::Out));
    preset.validate().expect("validate Synth Voice");

    SubgraphPresetEntry {
        name: "Synth Voice".into(),
        category: "Synth".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/synth-voice.cadpreset"),
        preset,
    }
}

fn build_factory_sampler_voice() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let smp = g
        .insert_node(
            "Sampler",
            NodeBody::Sampler(SamplerModule {
                path: None,
                root_midi: 60,
                one_shot: false,
                ..SamplerModule::default()
            }),
        )
        .expect("factory sampler");
    let flt = g
        .insert_node(
            "Tone Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 6_500.0,
                resonance: 0.14,
                ..FilterModule::default()
            }),
        )
        .expect("factory sampler filter");
    let env = g
        .insert_node(
            "Amp Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 300.0,
                sustain: 0.85,
                release_ms: 160.0,
                ..EnvModule::default()
            }),
        )
        .expect("factory sampler env");
    let vca = g
        .insert_node("Amp VCA", NodeBody::Vca(VcaModule::default()))
        .expect("factory sampler vca");

    g.connect_wire(
        (smp, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("smp -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");

    let members = BTreeSet::from([smp, flt, env, vca]);
    let gid = g
        .create_group("Sampler Voice", GroupScope::poly_default(), members.clone())
        .expect("factory sampler group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(
        gid,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    )
    .expect("pin cutoff");
    g.pin_group_macro(
        gid,
        Some(SafeTag::R),
        "Release",
        env,
        EnvModule::PARAM_RELEASE,
    )
    .expect("pin release");
    g.pin_group_macro(
        gid,
        Some(SafeTag::V),
        "Level",
        smp,
        SamplerModule::PARAM_LEVEL,
    )
    .expect("pin level");

    let mut preset = SubgraphPreset::extract(&g, "Sampler Voice", Some("Sampler".into()), &members)
        .expect("extract Sampler Voice");
    preset.entry_port = Some((smp, InPort::Events));
    preset.exit_port = Some((vca, OutPort::Out));
    preset.validate().expect("validate Sampler Voice");

    SubgraphPresetEntry {
        name: "Sampler Voice".into(),
        category: "Sampler".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/sampler-voice.cadpreset"),
        preset,
    }
}

fn build_factory_percussion_kit() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let split = g
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .expect("kit split");
    let kit_bus = g
        .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
        .expect("kit bus");

    // Pad 36 (C2): synthetic sine kick.
    let k_vco = g
        .insert_node(
            "Kick Osc",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz: 52.0,
                level: 0.90,
                ..VcoModule::default()
            }),
        )
        .expect("kick vco");
    let k_env = g
        .insert_node(
            "Kick Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 190.0,
                sustain: 0.0,
                release_ms: 35.0,
                ..EnvModule::default()
            }),
        )
        .expect("kick env");
    let k_vca = g
        .insert_node("Kick VCA", NodeBody::Vca(VcaModule::default()))
        .expect("kick vca");
    g.connect_wire(
        (split, OutPort::Out),
        (k_vco, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(STARTER_KICK_MIDI)),
    )
    .expect("split -> kick vco");
    g.connect_wire(
        (split, OutPort::Out),
        (k_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(STARTER_KICK_MIDI)),
    )
    .expect("split -> kick env");
    g.connect_wire(
        (k_vco, OutPort::Out),
        (k_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick vco -> vca");
    g.connect_wire(
        (k_env, OutPort::Out),
        (k_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("kick env -> vca");
    g.connect_wire(
        (k_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick vca -> bus");

    // Pad 38 (D2): filtered noise snare.
    let s_noise = g
        .insert_node(
            "Snare Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                highpass_hz: 420.0,
                lowpass_hz: 9_000.0,
                level: 0.70,
            }),
        )
        .expect("snare noise");
    let s_flt = g
        .insert_node(
            "Snare Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::BandPass,
                cutoff_hz: 1_800.0,
                resonance: 0.22,
                ..FilterModule::default()
            }),
        )
        .expect("snare flt");
    let s_env = g
        .insert_node(
            "Snare Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 135.0,
                sustain: 0.0,
                release_ms: 30.0,
                ..EnvModule::default()
            }),
        )
        .expect("snare env");
    let s_vca = g
        .insert_node("Snare VCA", NodeBody::Vca(VcaModule::default()))
        .expect("snare vca");
    g.connect_wire(
        (split, OutPort::Out),
        (s_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(STARTER_SNARE_MIDI)),
    )
    .expect("split -> snare env");
    g.connect_wire(
        (s_noise, OutPort::Out),
        (s_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("snare noise -> flt");
    g.connect_wire(
        (s_flt, OutPort::Out),
        (s_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("snare flt -> vca");
    g.connect_wire(
        (s_env, OutPort::Out),
        (s_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("snare env -> vca");
    g.connect_wire(
        (s_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("snare vca -> bus");

    // Pad 42 (F#2): crisp high-passed hat.
    let h_noise = g
        .insert_node(
            "Hat Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                highpass_hz: 6_400.0,
                lowpass_hz: 16_000.0,
                level: 0.55,
            }),
        )
        .expect("hat noise");
    let h_env = g
        .insert_node(
            "Hat Env",
            NodeBody::Env(EnvModule {
                attack_ms: 0.5,
                decay_ms: 48.0,
                sustain: 0.0,
                release_ms: 15.0,
                ..EnvModule::default()
            }),
        )
        .expect("hat env");
    let h_vca = g
        .insert_node("Hat VCA", NodeBody::Vca(VcaModule::default()))
        .expect("hat vca");
    g.connect_wire(
        (split, OutPort::Out),
        (h_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(STARTER_HAT_MIDI)),
    )
    .expect("split -> hat env");
    g.connect_wire(
        (h_noise, OutPort::Out),
        (h_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("hat noise -> vca");
    g.connect_wire(
        (h_env, OutPort::Out),
        (h_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("hat env -> vca");
    g.connect_wire(
        (h_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("hat vca -> bus");

    let members = BTreeSet::from([
        split, kit_bus, k_vco, k_env, k_vca, s_noise, s_flt, s_env, s_vca, h_noise, h_env, h_vca,
    ]);
    let gid = g
        .create_group("Percussion Kit", GroupScope::Visual, members.clone())
        .expect("factory kit group");
    let grp = g.group_mut(gid).expect("group");
    grp.kind = cadence_core::graph::GroupKind::Kit;
    grp.folded = true;
    g.pin_group_macro(
        gid,
        Some(SafeTag::D),
        "Kick Decay",
        k_env,
        EnvModule::PARAM_DECAY,
    )
    .expect("pin kick decay");
    g.pin_group_macro(
        gid,
        Some(SafeTag::S),
        "Snare Tone",
        s_flt,
        FilterModule::PARAM_CUTOFF,
    )
    .expect("pin snare tone");
    g.pin_group_macro(
        gid,
        Some(SafeTag::T),
        "Hat Decay",
        h_env,
        EnvModule::PARAM_DECAY,
    )
    .expect("pin hat decay");

    let mut preset = SubgraphPreset::extract(&g, "Percussion Kit", Some("Kit".into()), &members)
        .expect("extract Percussion Kit");
    preset.entry_port = Some((split, InPort::Events));
    preset.exit_port = Some((kit_bus, OutPort::Out));
    preset.validate().expect("validate Percussion Kit");

    SubgraphPresetEntry {
        name: "Percussion Kit".into(),
        category: "Kit".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/percussion-kit.cadpreset"),
        preset,
    }
}

fn build_factory_acid_line() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let vco = g
        .insert_node(
            "Acid VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.85,
                ..VcoModule::default()
            }),
        )
        .expect("acid vco");
    let flt = g
        .insert_node(
            "Acid Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::AcidLowPass,
                cutoff_hz: 460.0,
                resonance: 0.62,
                drive: 0.25,
                vel_amount: 0.45,
                ..FilterModule::default()
            }),
        )
        .expect("acid filter");
    let env = g
        .insert_node(
            "Acid Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 220.0,
                sustain: 0.05,
                release_ms: 90.0,
                ..EnvModule::default()
            }),
        )
        .expect("acid env");
    let vca = g
        .insert_node("Acid VCA", NodeBody::Vca(VcaModule::default()))
        .expect("acid vca");
    let drive = g
        .insert_node(
            "Acid Drive",
            NodeBody::Drive(DriveModule {
                drive: 0.35,
                tone_hz: 4_500.0,
                ..DriveModule::default()
            }),
        )
        .expect("acid drive");

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (vca, OutPort::Out),
        (drive, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vca -> drive");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (flt, InPort::Param(FilterModule::PARAM_CUTOFF)),
        mod_wire(0.55),
    )
    .expect("env -> acid cutoff");

    let members = BTreeSet::from([vco, flt, env, vca, drive]);
    let gid = g
        .create_group("Acid Line", GroupScope::Visual, members.clone())
        .expect("factory acid group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(
        gid,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    )
    .expect("pin cutoff");
    g.pin_group_macro(
        gid,
        Some(SafeTag::R),
        "Resonance",
        flt,
        FilterModule::PARAM_RESONANCE,
    )
    .expect("pin res");
    g.pin_group_macro(
        gid,
        Some(SafeTag::D),
        "Env Decay",
        env,
        EnvModule::PARAM_DECAY,
    )
    .expect("pin decay");
    g.pin_group_macro(
        gid,
        Some(SafeTag::G),
        "Drive",
        drive,
        DriveModule::PARAM_DRIVE,
    )
    .expect("pin drive");

    let mut preset = SubgraphPreset::extract(&g, "Acid Line", Some("Bass".into()), &members)
        .expect("extract Acid Line");
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((drive, OutPort::Out));
    preset.validate().expect("validate Acid Line");

    SubgraphPresetEntry {
        name: "Acid Line".into(),
        category: "Bass".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/acid-line.cadpreset"),
        preset,
    }
}

fn build_factory_pad_texture() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let vco = g
        .insert_node(
            "Pad VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                unison_voices: 5,
                unison_detune_cents: 18.0,
                unison_width: 0.90,
                level: 0.62,
                ..VcoModule::default()
            }),
        )
        .expect("pad vco");
    let flt = g
        .insert_node(
            "Pad Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_200.0,
                resonance: 0.18,
                ..FilterModule::default()
            }),
        )
        .expect("pad filter");
    let env = g
        .insert_node(
            "Pad Env",
            NodeBody::Env(EnvModule {
                attack_ms: 480.0,
                decay_ms: 900.0,
                sustain: 0.80,
                release_ms: 1_400.0,
                ..EnvModule::default()
            }),
        )
        .expect("pad env");
    let lfo = g
        .insert_node(
            "Pad LFO",
            NodeBody::Lfo(LfoModule {
                shape: LfoShape::Sine,
                rate_hz: 0.25,
                sync: false,
                bipolar: true,
                ..LfoModule::default()
            }),
        )
        .expect("pad lfo");
    let vca = g
        .insert_node("Pad VCA", NodeBody::Vca(VcaModule::default()))
        .expect("pad vca");
    let chorus = g
        .insert_node(
            "Pad Chorus",
            NodeBody::Chorus(ChorusPatch {
                rate_hz: 0.42,
                depth: 0.55,
                width: 0.95,
                mix: 0.48,
            }),
        )
        .expect("pad chorus");
    let reverb = g
        .insert_node(
            "Pad Reverb",
            NodeBody::Reverb(ReverbPatch {
                size: 0.78,
                decay_seconds: 4.2,
                damping_hz: 4_800.0,
                predelay_ms: 18.0,
                mix: 0.42,
                width: 0.95,
            }),
        )
        .expect("pad reverb");

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (lfo, OutPort::Out),
        (flt, InPort::Param(FilterModule::PARAM_CUTOFF)),
        mod_wire(0.18),
    )
    .expect("lfo -> pad cutoff");
    g.connect_wire(
        (vca, OutPort::Out),
        (chorus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vca -> chorus");
    g.connect_wire(
        (chorus, OutPort::Out),
        (reverb, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("chorus -> reverb");

    let all_members = BTreeSet::from([vco, flt, env, lfo, vca, chorus, reverb]);
    let gid = g
        .create_group(
            "Pad Texture",
            GroupScope::poly_default(),
            all_members.clone(),
        )
        .expect("factory pad group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(
        gid,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    )
    .expect("pin cutoff");
    g.pin_group_macro(
        gid,
        Some(SafeTag::A),
        "Attack",
        env,
        EnvModule::PARAM_ATTACK,
    )
    .expect("pin attack");
    g.pin_group_macro(
        gid,
        Some(SafeTag::R),
        "Release",
        env,
        EnvModule::PARAM_RELEASE,
    )
    .expect("pin release");

    let mut preset = SubgraphPreset::extract(&g, "Pad Texture", Some("Pad".into()), &all_members)
        .expect("extract Pad Texture");
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((reverb, OutPort::Out));
    preset.validate().expect("validate Pad Texture");

    SubgraphPresetEntry {
        name: "Pad Texture".into(),
        category: "Pad".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/pad-texture.cadpreset"),
        preset,
    }
}
