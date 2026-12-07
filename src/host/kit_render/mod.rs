//! Offline kit stem & `SubgraphPreset` exporter (`--render-kit`).
//!
//! Reads a `SubgraphPreset` drum/kit preset (`cadence_core::graph::load_preset`, or a
//! `cadence_core::graph::Project` drum-design project), renders each pad stem via
//! `render_graph_project_f32` / `compile_audition_score` into trimmed, click-free 16-bit
//! WAV files with RIFF `inst`/`smpl` root-key metadata, and emits validated
//! `SubgraphPreset` JSON (`SUBGRAPH_PRESET_VERSION = 1`, `NodeBody::Split` + pad chains +
//! `Kit Bus` wrapped in `GroupScope::Visual`).

mod extract;

use super::slugify_filename;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::dsp::{db_to_lin, hann_fade_out};
use cadence_core::graph::{
    save_preset, BusSpec, EventRoute, GroupKind, GroupScope, InPort, NodeBody, NodeId, OutPort,
    ParamId, ProjectGraph, SafeTag, SplitSpec, SubgraphPreset, WirePayload, MAX_MACRO_PINS,
    SUBGRAPH_PRESET_VERSION,
};
use cadence_core::rack::{SamplerModule, VcaModule};
use cadence_core::runtime::{MAX_AUDIO_SAMPLE_RATE_HZ, MIN_AUDIO_SAMPLE_RATE_HZ};
use cadence_core::sampler::{write_wav_with_metadata, SampleLoopMode, SampleMetadata};
use cadence_engine::audio::FLOAT_CLIP_THRESHOLD;
use extract::{
    extract_source_pads, load_source_document, render_pad_stem, truncate_printable,
    MAX_KIT_NAME_CHARS, MAX_NODE_NAME_CHARS, MAX_PIN_LABEL_CHARS, MAX_VOICE_PRESET_NAME_CHARS,
    ONSET_THRESHOLD,
};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// Trailing silence trim floor in dBFS (`db_to_lin(TAIL_THRESHOLD_DBFS)`).
const TAIL_THRESHOLD_DBFS: f32 = -72.0;
/// Smooth half-cosine fade-out duration at the trimmed tail end (milliseconds).
const TAIL_FADE_MS: f64 = 2.0;
/// Minimum tail fade length in samples.
const MIN_TAIL_FADE_FRAMES: usize = 16;
/// Stereo difference below which a voice is written as a compact mono WAV.
const MONO_EPSILON: f32 = 1e-5;

/// Configuration for [`render_kit`].
///
/// At least one output (`out_samples`+`out_preset`, `out_synth_preset`, or `out_voices_dir`)
/// must be provided. `out_samples` and `out_preset` must always be paired together.
#[derive(Clone, Debug)]
pub struct KitRenderOptions<'a> {
    pub source_project: &'a Path,
    pub out_samples: Option<&'a Path>,
    pub out_preset: Option<&'a Path>,
    pub out_synth_preset: Option<&'a Path>,
    pub out_voices_dir: Option<&'a Path>,
    pub kit_name_override: Option<&'a str>,
    pub sample_rate: u32,
    pub extra_sample_dirs: &'a [PathBuf],
    pub sample_roots_only: bool,
}

#[derive(Clone, Debug)]
pub struct RenderedVoiceSummary {
    pub index: usize,
    pub name: String,
    pub midi: u8,
    pub choke_group: Option<u8>,
    pub channels: u16,
    pub frames: usize,
    pub peak: f32,
    pub dc_abs: f32,
    pub wav_path: PathBuf,
    pub locator: String,
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub struct ExportedVoicePreset {
    pub index: usize,
    pub name: String,
    pub midi: u8,
    pub path: PathBuf,
    pub modules: usize,
    pub cables: usize,
    pub pins: usize,
}

#[derive(Clone, Debug)]
pub struct KitRenderSummary {
    pub kit_name: String,
    pub synth_kit_name: String,
    pub preset_path: Option<PathBuf>,
    pub synth_preset_path: Option<PathBuf>,
    pub synth_zone_count: usize,
    pub synth_pin_count: usize,
    pub voice_presets: Vec<ExportedVoicePreset>,
    pub sample_rate: u32,
    pub voices: Vec<RenderedVoiceSummary>,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PathAnchor {
    Relative,
    RootDir,
    Prefix(String),
}

struct NormalizedPath {
    anchor: PathAnchor,
    leading_parents: usize,
    segments: Vec<String>,
}

fn normalize_lexical(path: &Path) -> NormalizedPath {
    let mut anchor = PathAnchor::Relative;
    let mut leading_parents = 0usize;
    let mut segments = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => {
                anchor = PathAnchor::Prefix(prefix.as_os_str().to_string_lossy().into_owned());
            }
            Component::RootDir => {
                if anchor == PathAnchor::Relative {
                    anchor = PathAnchor::RootDir;
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if segments.pop().is_none() && anchor == PathAnchor::Relative {
                    leading_parents += 1;
                }
            }
            Component::Normal(os) => {
                segments.push(os.to_string_lossy().into_owned());
            }
        }
    }
    NormalizedPath {
        anchor,
        leading_parents,
        segments,
    }
}

/// Build a portable forward-slashed locator for `wav_path`, anchoring at
/// `factory-samples/...` whenever that directory appears in the normalized path,
/// otherwise returning a clean relative path (directly or relative to `preset_dir`).
fn portable_kit_locator(wav_path: &Path, preset_dir: Option<&Path>) -> Result<String> {
    let norm_wav = normalize_lexical(wav_path);
    ensure!(
        !norm_wav.segments.is_empty(),
        "Kit sample path '{}' has no filename",
        wav_path.display()
    );
    if let Some(pos) = norm_wav
        .segments
        .iter()
        .position(|p| p.eq_ignore_ascii_case("factory-samples"))
    {
        if pos + 1 < norm_wav.segments.len() {
            return Ok(norm_wav.segments[pos..].join("/"));
        }
    }
    if norm_wav.anchor == PathAnchor::Relative && norm_wav.leading_parents == 0 {
        return Ok(norm_wav.segments.join("/"));
    }
    if let Some(base) = preset_dir {
        let norm_base = normalize_lexical(base);
        if norm_wav.anchor == norm_base.anchor
            && norm_wav.leading_parents == norm_base.leading_parents
        {
            let common = norm_base
                .segments
                .iter()
                .zip(norm_wav.segments.iter())
                .take_while(|(a, b)| a == b)
                .count();
            if norm_wav.anchor == PathAnchor::Relative || common >= 1 {
                let mut rel = Vec::with_capacity(
                    norm_base.segments.len() - common + norm_wav.segments.len() - common,
                );
                rel.extend(std::iter::repeat_n("..", norm_base.segments.len() - common));
                for seg in &norm_wav.segments[common..] {
                    rel.push(seg.as_str());
                }
                let locator = rel.join("/");
                ensure!(
                    !locator.is_empty()
                        && !Path::new(&locator).is_absolute()
                        && !locator.starts_with('/'),
                    "Computed kit locator '{locator}' is not portable"
                );
                return Ok(locator);
            }
        }
    }
    bail!(
        "Kit sample path '{}' is outside factory-samples/ and cannot be expressed as a portable relative locator",
        wav_path.display()
    )
}

fn init_kit_split_bus_graph(
    kit_name: &str,
) -> Result<(ProjectGraph, NodeId, NodeId, BTreeSet<NodeId>)> {
    let mut graph = ProjectGraph::new();
    let split_id = graph.insert_node(
        truncate_printable(
            &format!("{kit_name} Split"),
            MAX_NODE_NAME_CHARS,
            "Kit Split",
        ),
        NodeBody::Split(SplitSpec::default()),
    )?;
    let bus_id = graph.insert_node(
        truncate_printable(&format!("{kit_name} Bus"), MAX_NODE_NAME_CHARS, "Kit Bus"),
        NodeBody::Bus(BusSpec::group()),
    )?;
    let members = BTreeSet::from([split_id, bus_id]);
    Ok((graph, split_id, bus_id, members))
}

fn save_kit_subgraph_preset(
    out_path: &Path,
    kit_name: &str,
    mut graph: ProjectGraph,
    members: BTreeSet<NodeId>,
    split_id: NodeId,
    bus_id: NodeId,
    macro_pins: Vec<(SafeTag, String, NodeId, ParamId)>,
) -> Result<PathBuf> {
    let kit_gid = graph.create_group(kit_name, GroupScope::Visual, members)?;
    if let Some(grp) = graph.group_mut(kit_gid) {
        grp.kind = GroupKind::Kit;
        grp.folded = true;
        if !macro_pins.is_empty() {
            grp.macro_pins = macro_pins;
        }
    }
    let preset = SubgraphPreset {
        version: SUBGRAPH_PRESET_VERSION,
        name: kit_name.to_owned(),
        category: Some("Kit".into()),
        graph,
        entry_port: Some((split_id, InPort::Events)),
        exit_port: Some((bus_id, OutPort::Out)),
    };
    preset.validate()?;
    save_preset(out_path, &preset)?;
    Ok(out_path.to_path_buf())
}

/// Export each active pad/voice of `opts.source_project` into any combination of:
/// - baked 16-bit WAV stems (`out_samples`) + `Split` kit `SubgraphPreset` (`out_preset`)
/// - live multi-pad modular synth `Split` kit `SubgraphPreset` (`out_synth_preset`)
/// - individual modular drum voice `SubgraphPreset`s (`out_voices_dir`)
pub fn render_kit(opts: &KitRenderOptions<'_>) -> Result<KitRenderSummary> {
    ensure!(
        opts.out_samples.is_some() == opts.out_preset.is_some(),
        "--out-samples and --out-preset must be specified together"
    );
    ensure!(
        opts.out_preset.is_some()
            || opts.out_synth_preset.is_some()
            || opts.out_voices_dir.is_some(),
        "--render-kit requires at least one output: --out-samples + --out-preset, --out-synth-preset, or --out-voices-dir"
    );
    ensure!(
        (MIN_AUDIO_SAMPLE_RATE_HZ..=MAX_AUDIO_SAMPLE_RATE_HZ).contains(&opts.sample_rate),
        "Sample rate must be between {MIN_AUDIO_SAMPLE_RATE_HZ} and {MAX_AUDIO_SAMPLE_RATE_HZ} Hz"
    );

    let doc = load_source_document(opts.source_project)?;
    let (source_name, pads) = extract_source_pads(&doc, opts.sample_rate)?;
    ensure!(
        !pads.is_empty(),
        "Source '{}' has no active pads to export",
        opts.source_project.display()
    );

    let kit_name = opts
        .kit_name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || truncate_printable(&source_name, MAX_KIT_NAME_CHARS, "Kit"),
            |s| truncate_printable(s, MAX_KIT_NAME_CHARS, "Kit"),
        );
    let synth_kit_name = if kit_name.to_ascii_lowercase().ends_with("synth") {
        kit_name.clone()
    } else {
        truncate_printable(
            &format!("{kit_name} Synth"),
            MAX_KIT_NAME_CHARS,
            "Kit Synth",
        )
    };

    let mut voices = Vec::new();
    let mut total_bytes = 0u64;
    let mut preset_path = None;

    if let (Some(out_samples), Some(out_preset)) = (opts.out_samples, opts.out_preset) {
        let preset_dir = out_preset.parent().filter(|p| !p.as_os_str().is_empty());
        portable_kit_locator(&out_samples.join("01-voice.wav"), preset_dir)?;

        std::fs::create_dir_all(out_samples).with_context(|| {
            format!(
                "Creating kit sample output directory {}",
                out_samples.display()
            )
        })?;
        if let Some(parent) = preset_dir {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("Creating kit preset output directory {}", parent.display())
            })?;
        }

        let fade_frames = ((opts.sample_rate as f64 * TAIL_FADE_MS / 1000.0).round() as usize)
            .max(MIN_TAIL_FADE_FRAMES);
        let tail_threshold = db_to_lin(TAIL_THRESHOLD_DBFS);

        let (mut baked_graph, split_id, bus_id, mut baked_members) =
            init_kit_split_bus_graph(&kit_name)?;
        voices.reserve(pads.len());

        for (idx, pad) in pads.iter().enumerate() {
            let frames = render_pad_stem(
                &doc,
                pad,
                opts.source_project,
                opts.extra_sample_dirs,
                opts.sample_roots_only,
                opts.sample_rate,
            )?;

            let onset = frames
                .iter()
                .position(|f| f[0].abs().max(f[1].abs()) > ONSET_THRESHOLD)
                .with_context(|| {
                    format!(
                        "Voice '{}' produced silence in {}",
                        pad.name,
                        opts.source_project.display()
                    )
                })?;
            let last_audible = frames
                .iter()
                .rposition(|f| f[0].abs().max(f[1].abs()) > tail_threshold)
                .unwrap_or(onset);
            let end = (last_audible + 1 + fade_frames).min(frames.len());
            ensure!(
                end > onset,
                "Voice '{}' produced an empty trimmed slice",
                pad.name
            );

            let slice = &frames[onset..end];
            let mut left: Vec<f32> = Vec::with_capacity(slice.len());
            let mut right: Vec<f32> = Vec::with_capacity(slice.len());
            let mut peak = 0.0_f32;
            let mut max_lr_diff = 0.0_f32;
            let mut sum_l = 0.0_f64;
            let mut sum_r = 0.0_f64;
            for &frame in slice {
                ensure!(
                    frame[0].is_finite() && frame[1].is_finite(),
                    "Voice '{}' produced non-finite samples",
                    pad.name
                );
                left.push(frame[0]);
                right.push(frame[1]);
                peak = peak.max(frame[0].abs()).max(frame[1].abs());
                max_lr_diff = max_lr_diff.max((frame[0] - frame[1]).abs());
                sum_l += f64::from(frame[0]);
                sum_r += f64::from(frame[1]);
            }
            ensure!(
                peak <= FLOAT_CLIP_THRESHOLD,
                "Voice '{}' peak {:.4} exceeds 0 dBFS",
                pad.name,
                peak
            );

            let actual_fade = fade_frames.min(left.len());
            let fade_start = left.len() - actual_fade;
            for i in 0..actual_fade {
                let t = if actual_fade <= 1 {
                    1.0_f32
                } else {
                    i as f32 / (actual_fade - 1) as f32
                };
                let gain = hann_fade_out(t);
                left[fade_start + i] *= gain;
                right[fade_start + i] *= gain;
            }

            let dc_abs = (sum_l.abs().max(sum_r.abs()) / left.len().max(1) as f64) as f32;
            let filename = format!(
                "{:02}-{}.wav",
                idx + 1,
                slugify_filename(&pad.name, "voice", true)
            );
            let wav_path = out_samples.join(&filename);
            let locator = portable_kit_locator(&wav_path, preset_dir)?;
            let meta = SampleMetadata {
                root_midi: pad.midi,
                has_root: true,
                low_midi: Some(pad.midi),
                high_midi: Some(pad.midi),
                low_vel: Some(0),
                high_vel: Some(127),
                ..SampleMetadata::default()
            };
            let is_mono = max_lr_diff < MONO_EPSILON;
            write_wav_with_metadata(
                &wav_path,
                &left,
                if is_mono { None } else { Some(&right) },
                opts.sample_rate,
                &meta,
            )?;
            let bytes = std::fs::metadata(&wav_path).map(|m| m.len()).unwrap_or(0);
            total_bytes += bytes;

            let sampler_id = baked_graph.insert_node(
                truncate_printable(&pad.name, MAX_NODE_NAME_CHARS, "Pad"),
                NodeBody::Sampler(SamplerModule {
                    path: Some(locator.clone()),
                    root_midi: pad.midi,
                    loop_mode: SampleLoopMode::Off,
                    one_shot: true,
                    ..SamplerModule::default()
                }),
            )?;
            let vca_id = baked_graph.insert_node(
                truncate_printable(&format!("{} VCA", pad.name), MAX_NODE_NAME_CHARS, "Pad VCA"),
                NodeBody::Vca(VcaModule::default()),
            )?;
            baked_graph.connect_wire(
                (split_id, OutPort::Out),
                (sampler_id, InPort::Events),
                WirePayload::Events(
                    EventRoute::single_pad(pad.midi).with_choke_group(pad.choke_group),
                ),
            )?;
            baked_graph.connect_wire(
                (sampler_id, OutPort::Out),
                (vca_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            baked_graph.connect_wire(
                (vca_id, OutPort::Out),
                (bus_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
            baked_members.insert(sampler_id);
            baked_members.insert(vca_id);

            voices.push(RenderedVoiceSummary {
                index: idx + 1,
                name: pad.name.clone(),
                midi: pad.midi,
                choke_group: pad.choke_group,
                channels: if is_mono { 1 } else { 2 },
                frames: left.len(),
                peak,
                dc_abs,
                wav_path,
                locator,
                bytes,
            });
        }

        preset_path = Some(save_kit_subgraph_preset(
            out_preset,
            &kit_name,
            baked_graph,
            baked_members,
            split_id,
            bus_id,
            Vec::new(),
        )?);
    }

    let mut synth_preset_path = None;
    let mut synth_zone_count = 0usize;
    let mut synth_pin_count = 0usize;
    let mut voice_presets = Vec::new();

    if let Some(out_synth_preset) = opts.out_synth_preset {
        if let Some(parent) = out_synth_preset
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).with_context(|| {
                format!(
                    "Creating synth kit preset output directory {}",
                    parent.display()
                )
            })?;
        }
        let (mut synth_graph, split_id, bus_id, mut all_members) =
            init_kit_split_bus_graph(&synth_kit_name)?;
        let mut remapped_pad_pins: Vec<Vec<(String, NodeId, ParamId)>> =
            Vec::with_capacity(pads.len());

        for pad in &pads {
            let ins = synth_graph.insert_preset(&pad.preset)?;
            let pad_nodes: BTreeSet<NodeId> = ins.node_map.values().copied().collect();
            for &nid in &pad_nodes {
                if let Some(NodeBody::Sampler(smp)) = synth_graph.node_mut(nid).map(|n| &mut n.body)
                {
                    smp.root_midi = pad.midi;
                }
            }
            if let Some((entry_nid, entry_port)) = ins.entry_port {
                synth_graph.connect_wire(
                    (split_id, OutPort::Out),
                    (entry_nid, entry_port),
                    WirePayload::Events(
                        EventRoute::single_pad(pad.midi).with_choke_group(pad.choke_group),
                    ),
                )?;
            }
            if let Some((exit_nid, exit_port)) = ins.exit_port {
                synth_graph.connect_wire(
                    (exit_nid, exit_port),
                    (bus_id, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
            }
            all_members.extend(pad_nodes.iter().copied());

            let mapped_pins = pad
                .pins
                .iter()
                .filter_map(|(lbl, old_nid, pid)| {
                    let new_nid = *ins.node_map.get(old_nid)?;
                    let prefixed = truncate_printable(
                        &format!("{} {}", pad.name, lbl),
                        MAX_PIN_LABEL_CHARS,
                        "Macro",
                    );
                    Some((prefixed, new_nid, *pid))
                })
                .collect();
            remapped_pad_pins.push(mapped_pins);
        }

        let max_depth = remapped_pad_pins.iter().map(Vec::len).max().unwrap_or(0);
        let mut macro_pins = Vec::new();
        let mut seen_targets = BTreeSet::new();
        'pin_loop: for depth in 0..max_depth {
            for pad_pins in &remapped_pad_pins {
                if let Some((lbl, nid, pid)) = pad_pins.get(depth) {
                    if seen_targets.insert((*nid, *pid)) {
                        let Some(&tag) = SafeTag::ALL.get(macro_pins.len()) else {
                            break 'pin_loop;
                        };
                        macro_pins.push((tag, lbl.clone(), *nid, *pid));
                        if macro_pins.len() >= MAX_MACRO_PINS {
                            break 'pin_loop;
                        }
                    }
                }
            }
        }

        synth_zone_count = pads.len();
        synth_pin_count = macro_pins.len();
        synth_preset_path = Some(save_kit_subgraph_preset(
            out_synth_preset,
            &synth_kit_name,
            synth_graph,
            all_members,
            split_id,
            bus_id,
            macro_pins,
        )?);
    }

    if let Some(out_voices_dir) = opts.out_voices_dir {
        std::fs::create_dir_all(out_voices_dir).with_context(|| {
            format!(
                "Creating voice preset output directory {}",
                out_voices_dir.display()
            )
        })?;
        let kit_slug = slugify_filename(&kit_name, "kit", true);
        voice_presets.reserve(pads.len());
        let mut used_filenames = BTreeSet::new();

        for (idx, pad) in pads.iter().enumerate() {
            let preset_name = truncate_printable(
                &format!("{kit_name} {}", pad.name),
                MAX_VOICE_PRESET_NAME_CHARS,
                "Drum",
            );
            let slug = slugify_filename(&pad.name, "voice", true);
            let base_filename = format!("{kit_slug}-{slug}.json");
            let filename = if used_filenames.insert(base_filename.clone()) {
                base_filename
            } else {
                let disambiguated = format!("{kit_slug}-{slug}-{}.json", idx + 1);
                used_filenames.insert(disambiguated.clone());
                disambiguated
            };
            let voice_path = out_voices_dir.join(filename);
            let mut voice_preset = pad.preset.clone();
            voice_preset.name = preset_name.clone();
            voice_preset.category = Some("Drum".into());
            voice_preset.validate()?;
            save_preset(&voice_path, &voice_preset)?;

            voice_presets.push(ExportedVoicePreset {
                index: idx + 1,
                name: preset_name,
                midi: pad.midi,
                path: voice_path,
                modules: voice_preset.graph.nodes().len(),
                cables: voice_preset.graph.wires().len(),
                pins: pad.pins.len(),
            });
        }
    }

    Ok(KitRenderSummary {
        kit_name,
        synth_kit_name,
        preset_path,
        synth_preset_path,
        synth_zone_count,
        synth_pin_count,
        voice_presets,
        sample_rate: opts.sample_rate,
        voices,
        total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::graph::load_preset;
    use cadence_core::rack::{
        EnvModule, NoiseColor, NoiseModule, TriggerMode, VcoModule, Waveform,
    };

    #[test]
    fn portable_kit_locator_anchors_factory_samples_relativizes_and_rejects_absolute_paths() {
        assert_eq!(
            portable_kit_locator(
                Path::new("/Users/alice/workspace/factory-samples/tr-808/01-bd.wav"),
                None,
            )
            .unwrap(),
            "factory-samples/tr-808/01-bd.wav"
        );
        assert_eq!(
            portable_kit_locator(Path::new("factory-samples/edm/02-sd.wav"), None).unwrap(),
            "factory-samples/edm/02-sd.wav"
        );
        assert!(portable_kit_locator(
            Path::new("/Users/alice/factory-samples/../private/01-bd.wav"),
            None,
        )
        .is_err());

        let dir = tempfile::tempdir().unwrap();
        let out_samples = dir.path().join("samples").join("my-kit");
        let out_preset = dir.path().join("presets").join("kits").join("my-kit.json");
        assert_eq!(
            portable_kit_locator(&out_samples.join("01-bd.wav"), out_preset.parent()).unwrap(),
            "../../samples/my-kit/01-bd.wav"
        );
        assert!(portable_kit_locator(&out_samples.join("01-bd.wav"), None).is_err());
    }

    #[test]
    fn render_kit_reads_split_subgraph_preset_and_emits_split_kit_subgraph_presets() {
        let dir = tempfile::tempdir().unwrap();
        let src_path = dir.path().join("source-kit.json");

        let mut g = ProjectGraph::new();
        let split_id = g
            .insert_node("Electro Split", NodeBody::Split(SplitSpec::default()))
            .unwrap();
        let bus_id = g
            .insert_node("Electro Bus", NodeBody::Bus(BusSpec::group()))
            .unwrap();
        let bd_vco = g
            .insert_node(
                "Kick",
                NodeBody::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: -12.0,
                    ..VcoModule::default()
                }),
            )
            .unwrap();
        let bd_env = g
            .insert_node(
                "BD Env",
                NodeBody::Env(EnvModule {
                    attack_ms: 1.0,
                    decay_ms: 90.0,
                    sustain: 0.0,
                    release_ms: 30.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            )
            .unwrap();
        let bd_vca = g
            .insert_node(
                "BD VCA",
                NodeBody::Vca(VcaModule {
                    gain: 0.65,
                    ..VcaModule::default()
                }),
            )
            .unwrap();
        g.connect_wire(
            (split_id, OutPort::Out),
            (bd_vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
        g.connect_wire(
            (bd_vco, OutPort::Out),
            (bd_vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
        g.connect_wire(
            (bd_env, OutPort::Out),
            (bd_vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
        g.connect_wire(
            (bd_vca, OutPort::Out),
            (bus_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

        let ch_noise = g
            .insert_node(
                "Closed Hat",
                NodeBody::Noise(NoiseModule {
                    color: NoiseColor::White,
                    level: 0.45,
                    ..NoiseModule::default()
                }),
            )
            .unwrap();
        let ch_env = g
            .insert_node(
                "CH Env",
                NodeBody::Env(EnvModule {
                    attack_ms: 0.5,
                    decay_ms: 35.0,
                    sustain: 0.0,
                    release_ms: 15.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            )
            .unwrap();
        let ch_vca = g
            .insert_node(
                "CH VCA",
                NodeBody::Vca(VcaModule {
                    gain: 0.5,
                    ..VcaModule::default()
                }),
            )
            .unwrap();
        g.connect_wire(
            (split_id, OutPort::Out),
            (ch_noise, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(42).with_choke_group(Some(1))),
        )
        .unwrap();
        g.connect_wire(
            (ch_noise, OutPort::Out),
            (ch_vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
        g.connect_wire(
            (ch_env, OutPort::Out),
            (ch_vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
        g.connect_wire(
            (ch_vca, OutPort::Out),
            (bus_id, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

        let members = BTreeSet::from([
            split_id, bus_id, bd_vco, bd_env, bd_vca, ch_noise, ch_env, ch_vca,
        ]);
        let gid = g
            .create_group("Electro Kit", GroupScope::Visual, members)
            .unwrap();
        g.group_mut(gid)
            .unwrap()
            .macro_pins
            .push((SafeTag::A, "Decay".into(), bd_env, ParamId(1)));

        let src_preset = SubgraphPreset {
            version: SUBGRAPH_PRESET_VERSION,
            name: "Electro Kit".into(),
            category: Some("Kit".into()),
            graph: g,
            entry_port: Some((split_id, InPort::Events)),
            exit_port: Some((bus_id, OutPort::Out)),
        };
        save_preset(&src_path, &src_preset).unwrap();

        let out_samples = dir.path().join("factory-samples").join("electro");
        let out_preset = dir.path().join("presets").join("kits").join("electro.json");
        let out_synth = dir
            .path()
            .join("presets")
            .join("kits")
            .join("electro-synth.json");
        let out_voices = dir.path().join("presets").join("drums");

        let summary = render_kit(&KitRenderOptions {
            source_project: &src_path,
            out_samples: Some(&out_samples),
            out_preset: Some(&out_preset),
            out_synth_preset: Some(&out_synth),
            out_voices_dir: Some(&out_voices),
            kit_name_override: None,
            sample_rate: 24_000,
            extra_sample_dirs: &[],
            sample_roots_only: false,
        })
        .unwrap();

        assert_eq!(summary.voices.len(), 2);
        assert_eq!(summary.voices[0].midi, 36);
        assert_eq!(summary.voices[1].midi, 42);
        assert_eq!(summary.voices[1].choke_group, Some(1));
        assert!(summary.voices[0].wav_path.is_file());
        assert!(summary.voices[1].wav_path.is_file());

        let baked = load_preset(&out_preset).unwrap();
        assert_eq!(baked.version, SUBGRAPH_PRESET_VERSION);
        assert_eq!(baked.category.as_deref(), Some("Kit"));
        let baked_kit = baked.graph.groups().values().next().unwrap();
        assert_eq!(baked_kit.scope, GroupScope::Visual);
        let baked_split = baked
            .graph
            .nodes()
            .values()
            .find(|n| matches!(n.body, NodeBody::Split(_)))
            .expect("baked kit must contain a Split node");
        let baked_routes: Vec<EventRoute> = baked
            .graph
            .wires()
            .values()
            .filter_map(|w| match w.payload {
                WirePayload::Events(r) if w.from.0 == baked_split.id => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(baked_routes.len(), 2);
        assert!(baked_routes
            .iter()
            .any(|r| r.low_midi == 42 && r.choke_group == Some(1)));

        let synth = load_preset(&out_synth).unwrap();
        assert_eq!(synth.version, SUBGRAPH_PRESET_VERSION);
        assert_eq!(summary.synth_zone_count, 2);
        assert_eq!(summary.synth_pin_count, 1);

        assert_eq!(summary.voice_presets.len(), 2);
        for vp in &summary.voice_presets {
            let loaded = load_preset(&vp.path).unwrap();
            assert_eq!(loaded.version, SUBGRAPH_PRESET_VERSION);
            assert_eq!(loaded.category.as_deref(), Some("Drum"));
        }
    }

    #[test]
    fn render_kit_disambiguates_colliding_voice_preset_slugs_and_honors_sample_roots_only() {
        let dir = tempfile::tempdir().unwrap();
        let root_dir = dir.path().join("explicit-samples");
        std::fs::create_dir_all(&root_dir).unwrap();
        let wav_path = root_dir.join("hit.wav");
        let pulse: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.25).sin() * 0.5).collect();
        write_wav_with_metadata(
            &wav_path,
            &pulse,
            None,
            24_000,
            &SampleMetadata {
                root_midi: 38,
                has_root: true,
                ..SampleMetadata::default()
            },
        )
        .unwrap();

        let mut g = ProjectGraph::new();
        let split_id = g
            .insert_node("Twin Split", NodeBody::Split(SplitSpec::default()))
            .unwrap();
        let bus_id = g
            .insert_node("Twin Bus", NodeBody::Bus(BusSpec::group()))
            .unwrap();
        let mut members = BTreeSet::from([split_id, bus_id]);
        for (pad_name, midi) in [("Perc!", 38u8), ("Perc?", 39u8)] {
            let smp = g
                .insert_node(
                    pad_name,
                    NodeBody::Sampler(SamplerModule {
                        path: Some("hit.wav".into()),
                        root_midi: midi,
                        one_shot: true,
                        ..SamplerModule::default()
                    }),
                )
                .unwrap();
            let vca = g
                .insert_node(
                    format!("{pad_name} VCA"),
                    NodeBody::Vca(VcaModule::default()),
                )
                .unwrap();
            g.connect_wire(
                (split_id, OutPort::Out),
                (smp, InPort::Events),
                WirePayload::Events(EventRoute::single_pad(midi)),
            )
            .unwrap();
            g.connect_wire(
                (smp, OutPort::Out),
                (vca, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
            g.connect_wire(
                (vca, OutPort::Out),
                (bus_id, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
            members.insert(smp);
            members.insert(vca);
        }
        g.create_group("Twin Kit", GroupScope::Visual, members)
            .unwrap();
        let src_path = dir.path().join("twin-kit.json");
        save_preset(
            &src_path,
            &SubgraphPreset {
                version: SUBGRAPH_PRESET_VERSION,
                name: "Twin Kit".into(),
                category: Some("Kit".into()),
                graph: g,
                entry_port: Some((split_id, InPort::Events)),
                exit_port: Some((bus_id, OutPort::Out)),
            },
        )
        .unwrap();

        let out_samples = dir.path().join("factory-samples").join("twin");
        let out_preset = dir.path().join("presets").join("kits").join("twin.json");
        let out_voices = dir.path().join("presets").join("drums");

        // With `sample_roots_only: true` and empty roots, `hit.wav` outside source dir fails.
        assert!(render_kit(&KitRenderOptions {
            source_project: &src_path,
            out_samples: Some(&out_samples),
            out_preset: Some(&out_preset),
            out_synth_preset: None,
            out_voices_dir: Some(&out_voices),
            kit_name_override: None,
            sample_rate: 24_000,
            extra_sample_dirs: &[],
            sample_roots_only: true,
        })
        .is_err());

        // With explicit `root_dir`, both colliding slugs export distinct voice preset files.
        let summary = render_kit(&KitRenderOptions {
            source_project: &src_path,
            out_samples: Some(&out_samples),
            out_preset: Some(&out_preset),
            out_synth_preset: None,
            out_voices_dir: Some(&out_voices),
            kit_name_override: None,
            sample_rate: 24_000,
            extra_sample_dirs: std::slice::from_ref(&root_dir),
            sample_roots_only: true,
        })
        .unwrap();
        assert_eq!(summary.voice_presets.len(), 2);
        assert_ne!(summary.voice_presets[0].path, summary.voice_presets[1].path);
        assert!(summary.voice_presets[0]
            .path
            .ends_with("twin-kit-perc.json"));
        assert!(summary.voice_presets[1]
            .path
            .ends_with("twin-kit-perc-2.json"));
        assert!(summary.voice_presets[0].path.is_file());
        assert!(summary.voice_presets[1].path.is_file());
    }
}
