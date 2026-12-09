use cadence_app::view::FrameView;
use cadence_app::App;
use cadence_core::macros::{MacroBinding, MacroControl};
use cadence_core::material::{
    ConductorSlots, Id, InstrumentInstance, Item, Key, Lane, Launchable, Modulation, Node,
    NodeBody, Placement, Project, Section, SectionInstance, TransformOp, ValuePoint, ValueUnit,
    VoiceSlots,
};
use cadence_core::mixer::{
    Channel, ChannelKind, ChannelParam, ChannelRef, ChannelSend, EffectDevice,
};
use cadence_core::music::{named_scale, parse_root_midi, NoteEvent};
use cadence_core::params::{InstrumentParam, ParamAddress, ValueMode};
use cadence_core::rack::RackPatch;
use cadence_core::runtime::{AudioSnapshot, ChannelMeter};
use cadence_core::sampler::{write_wav_with_metadata, SampleMetadata};
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::theme::Theme;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

pub const DEFAULT_W: u32 = 1440;
pub const DEFAULT_H: u32 = 860;
pub const STATUS: &str = "Metal · 48 kHz";

const DUMP_ENV: &str = "CADENCE_DUMP_GPU_DIR";

static GPU_POOL: OnceLock<Mutex<Vec<HeadlessGpu>>> = OnceLock::new();
static NO_GPU_ADAPTER: AtomicBool = AtomicBool::new(false);

struct PooledGpu(Option<HeadlessGpu>);

impl Drop for PooledGpu {
    fn drop(&mut self) {
        if let Some(gpu) = self.0.take() {
            if let Ok(mut pool) = GPU_POOL.get_or_init(|| Mutex::new(Vec::new())).lock() {
                pool.push(gpu);
            }
        }
    }
}

/// Check out a pooled `HeadlessGpu` resized to `(width, height)` for parallel test execution.
/// Returns cleanly without failing on GPU-less headless CI containers.
pub fn with_gpu(width: u32, height: u32, f: impl FnOnce(&mut HeadlessGpu)) {
    let pool = GPU_POOL.get_or_init(|| Mutex::new(Vec::new()));
    let existing = pool.lock().ok().and_then(|mut p| p.pop());
    let mut gpu = match existing {
        Some(gpu) => gpu,
        None => {
            if NO_GPU_ADAPTER.load(Ordering::Relaxed) {
                return;
            }
            match HeadlessGpu::new(width, height) {
                Ok(gpu) => gpu,
                Err(_) => {
                    NO_GPU_ADAPTER.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }
    };
    gpu.resize(width, height);
    let mut guard = PooledGpu(Some(gpu));
    f(guard.0.as_mut().expect("pooled gpu present"));
}

/// Render `frame` through `HeadlessGpu::render_rgba8` (single reusable `DisplayList` pass with
/// balanced clip stack and zero missing-glyph checks), assert `distinct_pixel_ratio > min_ratio`,
/// and optionally save PNG under `CADENCE_DUMP_GPU_DIR/<name>`.
pub fn render_checked(
    gpu: &mut HeadlessGpu,
    name: &str,
    frame: &FrameView,
    theme: &Theme,
    min_ratio: f32,
) -> Vec<u8> {
    let w = gpu.width();
    let h = gpu.height();
    let rgba = gpu
        .render_rgba8(frame, theme)
        .unwrap_or_else(|e| panic!("GPU render failed for {name}: {e:#}"));
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > min_ratio,
        "{name}: rendered too few non-canvas pixels ({ratio:.3} <= {min_ratio:.3})"
    );
    maybe_save_png(name, w, h, &rgba);
    rgba
}

/// Save an RGBA8 framebuffer as a PNG when `CADENCE_DUMP_GPU_DIR` is set.
pub fn maybe_save_png(name: &str, width: u32, height: u32, rgba: &[u8]) {
    if let Ok(dir) = std::env::var(DUMP_ENV) {
        let base = PathBuf::from(dir);
        let root = if base.is_relative() {
            repo_root().join(base)
        } else {
            base
        };
        let path = root.join(name);
        save_rgba8_png(&path, width, height, rgba)
            .unwrap_or_else(|e| panic!("saving {name}: {e:#}"));
    }
}

/// Resolve the repository root from `crates/gui`.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// Build a self-contained multi-section, multi-channel synthetic showcase song
/// (32 bars, 13 channels, 9 instruments, Conductor section badges, Macros, and inline transforms).
pub fn build_showcase_project() -> (Project, PathBuf) {
    let mut project = Project::demo();
    project.title = "Afterglow Showcase".into();
    project.bars = 32;
    project.bpm = 124.0;
    project.feel = Some(0.16);

    // Rename lead instrument to "Anthem Lead" and add extra channels/instruments so Mixer
    // console scrolling (`page_size = 10`) exercises `<` and `>` overflow rails cleanly.
    project.instruments[0].name = "Anthem Lead".into();
    let music_group_id = project
        .mixer
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Group)
        .expect("Music group channel")
        .id;
    let echo_return_id = project
        .mixer
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Return)
        .expect("Echo return channel")
        .id;

    let mut next_id = project.max_id() + 1;
    let mut alloc = || {
        let id = next_id;
        next_id += 1;
        id
    };

    let verb_ret_id = alloc();
    let mut verb_ret = Channel::new(verb_ret_id, ChannelKind::Return, "Verb");
    verb_ret.strip.gain = 0.35;
    verb_ret.inserts.push(EffectDevice::reverb(alloc()));
    project.mixer.channels.push(verb_ret);

    let drums_grp_id = alloc();
    let drums_grp = Channel::new(drums_grp_id, ChannelKind::Group, "DrumBus");
    project.mixer.channels.push(drums_grp);

    let extra_specs = [
        ("Pad", RackPatch::default_synth(), music_group_id),
        ("Arp", RackPatch::default_synth(), music_group_id),
        ("Pluck", RackPatch::default_synth(), music_group_id),
        ("Sub", RackPatch::default_synth(), music_group_id),
        ("Hats", RackPatch::default_synth(), drums_grp_id),
        ("Snare", RackPatch::default_synth(), drums_grp_id),
    ];
    let motif_id = project.nodes[0].id;
    let harmony_id = project.nodes[1].id;
    project.harmony = Some(harmony_id);

    for (idx, (name, rack, bus)) in extra_specs.into_iter().enumerate() {
        let ch_id = alloc();
        let mut ch = Channel::new(ch_id, ChannelKind::Audio, name);
        ch.output = ChannelRef::Channel(bus);
        if idx % 2 == 0 {
            ch.sends.push(ChannelSend {
                target: echo_return_id,
                amount: 0.18,
            });
        }
        project.mixer.channels.push(ch);

        let inst_id = alloc();
        project.instruments.push(InstrumentInstance {
            id: inst_id,
            name: name.into(),
            rack,
            channel: ch_id,
        });

        let lane_id = alloc();
        let mut lane = Lane::new(lane_id, name, inst_id);
        if idx == 1 {
            lane.voice = VoiceSlots {
                transpose: Some(12),
                dynamics: Some(0.80),
                feel: None,
            };
        } else if idx == 4 {
            lane.voice = VoiceSlots {
                transpose: None,
                dynamics: None,
                feel: Some(0.18),
            };
        }
        let node_id = if idx % 2 == 0 {
            let n = alloc();
            project.nodes.push(Node::named(
                n,
                format!("{name} Line"),
                NodeBody::Notes {
                    length_steps: 16,
                    events: degree_events(&[
                        Some(0),
                        None,
                        Some(2),
                        None,
                        Some(4),
                        None,
                        Some(7),
                        None,
                    ]),
                },
            ));
            n
        } else {
            motif_id
        };
        lane.launch.push(Launchable::new(node_id));
        lane.placements
            .push(Placement::new(alloc(), node_id, 0, 32 * 16));
        project.lanes.push(lane);
    }

    // Extend primary demo lanes across the full 32-bar form.
    for lane in project.lanes.iter_mut().take(3) {
        if let Some(last) = lane.placements.last_mut() {
            last.length_steps = (32 * 16u32).saturating_sub(last.start_step.max(0) as u32);
        }
    }

    // Build 4 sections with rich Conductor overrides (key, harmony, tempo, feel, pinned values).
    let lift_harm_id = alloc();
    project.nodes.push(Node::named(
        lift_harm_id,
        "Chorus Lift",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 3.0,
                },
            ],
        },
    ));

    let lead_inst_id = project.instruments[0].id;
    let lead_cutoff = InstrumentParam::parse_for_rack("cutoff", &project.instruments[0].rack, true)
        .map(|p| ParamAddress::from_instrument(lead_inst_id, p));

    let intro_id = alloc();
    let verse_id = alloc();
    let chorus_id = alloc();
    let outro_id = alloc();

    let intro = Section::new(intro_id, "Intro", 8 * 16);
    let verse = Section::new(verse_id, "Verse", 8 * 16);
    let mut chorus = Section::new(chorus_id, "Chorus", 8 * 16);
    chorus.conductor = ConductorSlots {
        key: Some(Key {
            root_midi: parse_root_midi("F4").unwrap(),
            scale: named_scale("major").unwrap(),
        }),
        harmony: Some(lift_harm_id),
        tempo: Some(128.0),
        feel: Some(0.0),
        time_signature: None,
    };
    if let Some(addr) = lead_cutoff {
        chorus.values.push((addr, 4200.0));
    }
    let outro = Section::new(outro_id, "Outro", 8 * 16);

    project.sections = vec![intro, verse, chorus, outro];
    project.instances = vec![
        SectionInstance::new(alloc(), intro_id, 0),
        SectionInstance::new(alloc(), verse_id, 8 * 16),
        SectionInstance::new(alloc(), chorus_id, 16 * 16),
        SectionInstance::new(alloc(), outro_id, 24 * 16),
    ];

    // Add a couple of Project Macros bound to Anthem Lead so MIDI badge overlays light up cleanly.
    if let Some(addr) = lead_cutoff {
        project.macros.push(MacroControl {
            index: 0,
            name: "Lead Brightness".into(),
            value: 0.68,
            bindings: vec![MacroBinding {
                target: addr,
                min: 0.15,
                max: 0.92,
            }],
        });
    }
    if let Some(res) =
        InstrumentParam::parse_for_rack("resonance", &project.instruments[0].rack, true)
    {
        project.macros.push(MacroControl {
            index: 1,
            name: "Lead Bite".into(),
            value: 0.42,
            bindings: vec![MacroBinding {
                target: ParamAddress::from_instrument(lead_inst_id, res),
                min: 0.10,
                max: 0.78,
            }],
        });
    }

    // Add an unnamed inline transform + a named bypassed transform so Composition Graph
    // showcases folded 1-pointer inline chains and bypassed cards out of the box.
    let inline_trans_id = alloc();
    project.nodes.push(Node::new(
        inline_trans_id,
        NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 5 },
            bypassed: false,
            main: motif_id,
            side: Vec::new(),
        },
    ));
    let lead_lane_id = project.lanes[0].id;
    if let Some(chorus_sec) = project.sections.iter_mut().find(|s| s.id == chorus_id) {
        chorus_sec.items.push(Item::Play {
            lane: lead_lane_id,
            placement: Placement::new(alloc(), inline_trans_id, 0, 8 * 16),
        });
    }

    project
        .validate()
        .expect("synthetic showcase project validates");
    (project, PathBuf::from("showcase.json"))
}

/// Build a deterministic live `AudioSnapshot` populated with master/track waveforms and meters.
pub fn build_snapshot(project: &Project, step: u64) -> AudioSnapshot {
    let wave: Vec<f32> = (0..256)
        .map(|i| {
            let t = i as f32 / 256.0 * std::f32::consts::TAU;
            (t * 2.0).sin() * 0.48 + (t * 5.0).sin() * 0.22 + (t * 9.0).sin() * 0.10
        })
        .collect();
    let mut meters = vec![ChannelMeter {
        channel: ChannelRef::Master,
        input_peak: [0.76, 0.72],
        input_peak_hold: [0.84, 0.80],
        output_peak: [0.76, 0.72],
        output_peak_hold: [0.84, 0.80],
        output_rms: [0.54, 0.50],
        stereo_correlation: 0.72,
        hot: false,
        clipped: false,
    }];
    for (idx, ch) in project.mixer.channels.iter().enumerate() {
        let lvl = (0.36 + ((idx * 13) % 7) as f32 * 0.06).min(0.84);
        meters.push(ChannelMeter {
            channel: ChannelRef::Channel(ch.id),
            input_peak: [lvl, (lvl * 0.93).min(0.82)],
            input_peak_hold: [(lvl + 0.05).min(0.88), (lvl + 0.04).min(0.86)],
            output_peak: [lvl, (lvl * 0.93).min(0.82)],
            output_peak_hold: [(lvl + 0.05).min(0.88), (lvl + 0.04).min(0.86)],
            output_rms: [lvl * 0.7, (lvl * 0.65).min(0.60)],
            stereo_correlation: 0.80,
            hot: false,
            clipped: false,
        });
    }
    let mut track_ids = [0u64; 16];
    for (i, inst) in project.instruments.iter().take(16).enumerate() {
        track_ids[i] = inst.id;
    }
    AudioSnapshot {
        playing: true,
        absolute_step: step,
        step_fraction: 0.35,
        sample_rate: 48_000,
        peak: 0.76,
        peak_left: 0.76,
        peak_right: 0.72,
        waveform: wave.clone(),
        track_count: project.instruments.len(),
        track_ids,
        track_waveforms: vec![wave; project.instruments.len()],
        channel_meters: meters,
        ..AudioSnapshot::default()
    }
}

/// Fraction of pixels whose RGB channel sum differs by more than 18 between two equal-size RGBA8 buffers.
pub fn frame_diff_ratio(a: &[u8], b: &[u8]) -> f32 {
    assert_eq!(a.len(), b.len());
    let total = (a.len() / 4).max(1);
    let mut changed = 0usize;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        let diff = (pa[0] as i32 - pb[0] as i32).abs()
            + (pa[1] as i32 - pb[1] as i32).abs()
            + (pa[2] as i32 - pb[2] as i32).abs();
        if diff > 18 {
            changed += 1;
        }
    }
    changed as f32 / total as f32
}

/// Clear pre-existing channel/master inserts and conflicting FX/ChannelGain automation so
/// deterministic FX and metering fixtures stay within `MAX_INSERTS`/`MAX_EFFECT_DEVICES`.
pub fn reset_inserts_and_channel_gain_automation(project: &mut Project) {
    project.mixer.master.inserts.clear();
    for ch in &mut project.mixer.channels {
        ch.inserts.clear();
    }
    project.modulations.retain(|m| {
        !matches!(
            m.target,
            ParamAddress::Effect { .. }
                | ParamAddress::Channel {
                    param: ChannelParam::Gain,
                    ..
                }
        )
    });
    for mac in &mut project.macros {
        mac.bindings.retain(|b| {
            !matches!(
                b.target,
                ParamAddress::Effect { .. }
                    | ParamAddress::Channel {
                        param: ChannelParam::Gain,
                        ..
                    }
            )
        });
    }
}

/// Write a synthetic mono 16-bit PCM WAV fixture via `cadence_core::sampler::write_wav_with_metadata`.
pub fn write_test_wav(path: &Path, frames: usize, sample_rate: u32) {
    let samples: Vec<f32> = (0..frames)
        .map(|i| {
            let t = i as f32 / sample_rate as f32;
            let env = (1.0 - i as f32 / frames.max(1) as f32).clamp(0.0, 1.0);
            (2.0 * std::f32::consts::PI * 220.0 * t).sin() * env * 0.6
        })
        .collect();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create test WAV parent dir");
    }
    write_wav_with_metadata(
        path,
        &samples,
        None,
        sample_rate,
        &SampleMetadata::default(),
    )
    .unwrap_or_else(|e| panic!("writing test WAV {}: {e:#}", path.display()));
}

/// RAII temporary directory under `std::env::temp_dir()` for self-contained GPU test fixtures.
pub struct TempTestDir(PathBuf);

impl TempTestDir {
    pub fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("cadence-gui-{prefix}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Build sparse [`NoteEvent`] entries from zero-based scale degrees (`None` = rest).
pub fn degree_events(degrees: &[Option<i16>]) -> Vec<NoteEvent> {
    degrees
        .iter()
        .enumerate()
        .filter_map(|(step, deg)| {
            deg.map(|d| {
                NoteEvent::degree(step as u32, d + 1)
                    .with_velocity(0.8)
                    .with_gate(0.75)
            })
        })
        .collect()
}

pub fn instrument_id_named(app: &App, name: &str) -> Id {
    app.project()
        .instruments
        .iter()
        .find(|i| i.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("instrument '{name}' missing"))
        .id
}

pub fn channel_id_named(app: &App, name: &str) -> Id {
    app.project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("channel '{name}' missing"))
        .id
}

pub fn node_id_named(app: &App, name: &str) -> Id {
    app.project()
        .nodes
        .iter()
        .find(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(name))
        })
        .unwrap_or_else(|| panic!("node '{name}' missing"))
        .id
}

pub fn lane_id_named(app: &App, name: &str) -> Id {
    app.project()
        .lanes
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("lane '{name}' missing"))
        .id
}

pub fn section_id_named(app: &App, name: &str) -> Id {
    app.project()
        .sections
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("section '{name}' missing"))
        .id
}

/// Resolve an automatable Rack instrument parameter address by instrument and parameter name.
pub fn instrument_param_addr(app: &App, instrument_name: &str, param_name: &str) -> ParamAddress {
    let inst = app
        .project()
        .instruments
        .iter()
        .find(|i| i.name.eq_ignore_ascii_case(instrument_name))
        .unwrap_or_else(|| panic!("instrument '{instrument_name}' missing"));
    let param =
        InstrumentParam::parse_for_rack(param_name, &inst.rack, true).unwrap_or_else(|| {
            panic!("automatable parameter '{param_name}' missing on '{instrument_name}'")
        });
    ParamAddress::from_instrument(inst.id, param)
}

#[test]
fn fixture_normalization_survives_max_fx_budget_and_conflicting_gain_automation() {
    use cadence_core::mixer::{
        CompressorPatch, EffectKind, EffectParam, EqPatch, MAX_EFFECT_DEVICES, MAX_INSERTS,
    };

    let mut project = Project::demo();
    let mut next_id = project.max_id() + 1;

    let mut total_fx = project.mixer.master.inserts.len()
        + project
            .mixer
            .channels
            .iter()
            .map(|c| c.inserts.len())
            .sum::<usize>();
    while project.mixer.master.inserts.len() < MAX_INSERTS && total_fx < MAX_EFFECT_DEVICES {
        project.mixer.master.inserts.push(EffectDevice {
            id: next_id,
            name: format!("Packed Master EQ {next_id}"),
            bypassed: false,
            kind: EffectKind::Eq(EqPatch::default()),
        });
        next_id += 1;
        total_fx += 1;
    }
    for ch in &mut project.mixer.channels {
        while ch.inserts.len() < MAX_INSERTS && total_fx < MAX_EFFECT_DEVICES {
            ch.inserts.push(EffectDevice {
                id: next_id,
                name: format!("Packed Ch EQ {next_id}"),
                bypassed: false,
                kind: EffectKind::Eq(EqPatch::default()),
            });
            next_id += 1;
            total_fx += 1;
        }
    }
    assert_eq!(total_fx, MAX_EFFECT_DEVICES);

    let packed_dev_id = project.mixer.master.inserts[0].id;
    let ch0_id = project.mixer.channels[0].id;
    let node_id = next_id;
    next_id += 1;
    project.nodes.push(Node::named(
        node_id,
        "Stress Auto",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    project.modulations.push(Modulation {
        id: next_id,
        name: "Packed Dev Mod".into(),
        node: node_id,
        target: ParamAddress::Effect {
            device: packed_dev_id,
            param: EffectParam::Low,
        },
    });
    next_id += 1;
    project.modulations.push(Modulation {
        id: next_id,
        name: "Conflicting Ch0 Gain".into(),
        node: node_id,
        target: ParamAddress::Channel {
            channel: ChannelRef::Channel(ch0_id),
            param: ChannelParam::Gain,
        },
    });
    next_id += 1;
    project.macros.push(MacroControl {
        index: 0,
        name: "Stress Macro".into(),
        value: 0.5,
        bindings: vec![
            MacroBinding {
                target: ParamAddress::Effect {
                    device: packed_dev_id,
                    param: EffectParam::Low,
                },
                min: 0.2,
                max: 0.8,
            },
            MacroBinding {
                target: ParamAddress::Channel {
                    channel: ChannelRef::Channel(ch0_id),
                    param: ChannelParam::Gain,
                },
                min: 0.1,
                max: 0.9,
            },
        ],
    });
    project.validate().expect("stress fixture validates");

    reset_inserts_and_channel_gain_automation(&mut project);

    let mut alloc_id = next_id;
    for i in 0..4 {
        project.mixer.master.inserts.push(EffectDevice {
            id: alloc_id,
            name: format!("Test Master {i}"),
            bypassed: false,
            kind: EffectKind::Eq(EqPatch::default()),
        });
        alloc_id += 1;
        project.mixer.channels[0].inserts.push(EffectDevice {
            id: alloc_id,
            name: format!("Test Ch0 {i}"),
            bypassed: false,
            kind: EffectKind::Eq(EqPatch::default()),
        });
        alloc_id += 1;
    }
    project.mixer.channels[1].inserts.push(EffectDevice {
        id: alloc_id,
        name: "Test Ch1 Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch::default()),
    });
    alloc_id += 1;
    if let Some(grp) = project
        .mixer
        .channels
        .iter_mut()
        .find(|c| c.kind == ChannelKind::Group)
    {
        grp.inserts.push(EffectDevice {
            id: alloc_id,
            name: "Test Group Comp".into(),
            bypassed: false,
            kind: EffectKind::Compressor(CompressorPatch::default()),
        });
    }
    project
        .validate()
        .expect("normalized fixture must validate after pushing dedicated test FX");
    assert!(project.modulations.iter().all(|m| !matches!(
        m.target,
        ParamAddress::Channel {
            param: ChannelParam::Gain,
            ..
        }
    )));
    assert!(project.macros[0].bindings.is_empty());
}

#[test]
fn gpu_render_suite_uses_typed_actions_without_raw_key_dispatch() {
    let gpu_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/gpu");
    let forbidden_anywhere = [concat!(".handle_", "key("), concat!(".type_", "text(")];
    let key_free_files = [
        "arrange_and_graph.rs",
        "common.rs",
        "fx.rs",
        "mixer_and_metering.rs",
        "sample_deck.rs",
        "shaders.rs",
        "staging_macros_devices.rs",
    ];
    let press_keys_token = concat!(".press_", "keys(");

    let mut checked = 0usize;
    for entry in std::fs::read_dir(&gpu_dir).expect("read crates/gui/tests/gpu") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .expect("utf-8 filename");
        let source = std::fs::read_to_string(&path).expect("read gpu test file");
        for needle in forbidden_anywhere {
            assert!(
                !source.contains(needle),
                "{name} must not call `{needle}`; drive GPU render fixtures through typed Actions and App view helpers"
            );
        }
        if key_free_files.contains(&name) {
            assert!(
                !source.contains(press_keys_token),
                "{name} must not call `{press_keys_token}`; use typed Actions and App view helpers"
            );
        }
        checked += 1;
    }
    assert!(
        checked >= key_free_files.len(),
        "expected all GPU test modules to be inspected"
    );
}
