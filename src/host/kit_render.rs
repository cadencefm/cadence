//! Offline kit export: renders/exports each isolated Audio channel of a Cadence source
//! project into trimmed, click-free 16-bit WAV samples + a baked sample-kit preset,
//! a live multi-zone modular synth kit preset (`--out-synth-preset`), and/or individual
//! 1-zone modular drum voice presets (`--out-voices-dir`).
use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::load_project_samples;
use cadence_core::dsp::extract_trimmed_voice_buffers;
use cadence_core::mixer::{LiveFlags, Rack, RackRef, RackRole};
use cadence_core::params::InstrumentParam;
use cadence_core::presets::{RackPreset, RACK_PRESET_VERSION};
use cadence_core::rack::{drum_midi, PanelPin, RackParam, RackPatch, RackZone, MAX_PANEL_PINS};
use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata};
use cadence_core::store::Destination;
use cadence_core::wav::WavFormat;
use cadence_engine::audio;
use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// -72 dBFS threshold for trailing silence trimming (computed via `cadence_core::dsp::db_to_lin`).
const TAIL_THRESHOLD_DB: f32 = -72.0;
/// Sample-accurate onset threshold for leading silence trimming.
const ONSET_THRESHOLD: f32 = 1e-6;
/// Smooth half-cosine fade-out duration at the trimmed tail end (milliseconds).
const TAIL_FADE_MS: f64 = 2.0;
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

fn slugify_voice(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !out.ends_with('-')
            && !out.is_empty()
        {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "voice".into()
    } else {
        trimmed.to_string()
    }
}

fn remap_pin_to_zone(pin: &PanelPin, zone_id: u16, voice_name: &str) -> Option<PanelPin> {
    let target = match pin.target {
        InstrumentParam::Zone { param, .. } => InstrumentParam::Zone {
            zone: zone_id,
            param,
        },
        InstrumentParam::Module { module, param, .. } => InstrumentParam::Module {
            zone: zone_id,
            module,
            param,
        },
        InstrumentParam::Cable { cable, .. } => InstrumentParam::Cable {
            zone: zone_id,
            cable,
        },
        InstrumentParam::Rack { .. } => return None,
    };
    let voice_trimmed = voice_name.trim();
    let pin_label = pin.display_label().trim();
    let already_prefixed =
        pin_label
            .split_at_checked(voice_trimmed.len())
            .is_some_and(|(head, rest)| {
                head.eq_ignore_ascii_case(voice_trimmed) && rest.starts_with([' ', '-', '·', ':'])
            });
    let raw_label = if already_prefixed || voice_trimmed.is_empty() {
        pin_label.to_string()
    } else {
        format!("{voice_trimmed} {pin_label}")
    };
    let label: String = raw_label
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    Some(PanelPin { target, label })
}

fn voice_reference_velocity(score: &cadence_core::score::ScoreWindow, rack_id: u64) -> f32 {
    let Some(rack_idx) = score.rack_index(rack_id) else {
        return 1.0;
    };
    let mut max_vel = 0.0_f32;
    for ev in score.events() {
        if usize::from(ev.rack_idx) == rack_idx {
            max_vel = max_vel.max(ev.velocity.clamp(0.0, 1.0));
            for tone in ev.chord_tones() {
                max_vel = max_vel.max(tone.velocity.clamp(0.0, 1.0));
            }
        }
    }
    if max_vel > 0.05 {
        max_vel
    } else {
        1.0
    }
}

fn resolve_rack_voice(rack: &Rack) -> Result<&RackPatch> {
    ensure!(
        rack.chain.is_empty(),
        "Voice Rack '{}' has {} chain effect(s) that cannot be embedded into a RackZone; fold FX into the Rack patch before synth kit export",
        rack.name,
        rack.chain.len()
    );
    let patch = rack.voice_patch().with_context(|| {
        format!(
            "Sound Rack '{}' has no voice patch for synth kit export",
            rack.name
        )
    })?;
    ensure!(
        patch.zones.len() == 1,
        "Voice Rack '{}' has {} zones; synth kit export requires a 1-zone Voice Rack per drum voice",
        rack.name,
        patch.zones.len()
    );
    Ok(patch)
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

/// The full path of `path` with every link in it followed, whether or not all of it exists yet.
fn real_location(path: &Path) -> Result<PathBuf> {
    let full = std::path::absolute(path)?;
    for folder in full.ancestors() {
        if let Ok(real) = folder.canonicalize() {
            return Ok(real.join(full.strip_prefix(folder)?));
        }
    }
    Ok(full)
}

/// Build a portable forward-slashed locator for `wav_path`, anchoring at
/// `factory-samples/...` whenever that directory appears in the normalized path,
/// otherwise returning a clean relative path (either directly or relative to
/// `preset_dir`). Never emits a raw absolute host OS path.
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
            // For absolute paths, require at least one shared non-root ancestor directory so
            // unrelated host directories (e.g. `/var/...` vs `/etc/...`) are rejected cleanly.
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

/// Export each active Audio channel of `opts.source_project` into any combination of:
/// - baked 16-bit WAV samples (`out_samples`) + `[Sampler -> Out]` `RackPreset` (`out_preset`)
/// - live multi-zone modular synth kit `RackPreset` (`out_synth_preset`)
/// - individual 1-zone modular synth drum voice `RackPreset`s (`out_voices_dir`)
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

    let (project, base_flags) = cadence_formats::project::load_document(opts.source_project)?;
    project.validate()?;

    let voice_racks: Vec<_> = project
        .racks
        .iter()
        .filter(|r| r.role() == RackRole::Voice)
        .filter(|r| !base_flags.rack_muted(RackRef::Rack(r.id)))
        .collect();
    ensure!(
        !voice_racks.is_empty(),
        "Source project '{}' has no active Voice Racks to export",
        opts.source_project.display()
    );

    let kit_name = opts
        .kit_name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(project.title.trim())
        .to_string();
    let synth_kit_name = if kit_name.to_ascii_lowercase().ends_with("synth") {
        kit_name.clone()
    } else {
        format!("{kit_name} Synth")
    };

    // Resolve canonical MIDI note + choke group once so baked kit, live synth kit,
    // and single-voice presets share identical mappings.
    let mut used_notes = Vec::with_capacity(voice_racks.len());
    let mut mappings = Vec::with_capacity(voice_racks.len());
    for rack in &voice_racks {
        let (midi, choke) = drum_midi::infer_mapping(&rack.name, &used_notes);
        used_notes.push(midi);
        mappings.push((midi, choke));
    }

    // A combined export must reject an unsupported synth graph before writing
    // the first WAV. Both paths also read the same groove bank snapshot.
    let mut resolved_voices = Vec::new();
    if opts.out_synth_preset.is_some() || opts.out_voices_dir.is_some() {
        for (rack, &(midi, choke_group)) in voice_racks.iter().zip(&mappings) {
            resolved_voices.push((rack, resolve_rack_voice(rack)?, midi, choke_group));
        }
    }
    let song_folder = cadence_core::store::folder_of(opts.source_project);
    let groove_roots = [song_folder.clone(), song_folder.join("presets")];
    let grooves = cadence_formats::filter_grooves::load_filter_grooves_from_roots(&groove_roots)
        .compiled_bank();
    let mut voices = Vec::new();
    let mut total_bytes = 0u64;
    let mut preset_path = None;

    if let (Some(out_samples), Some(out_preset)) = (opts.out_samples, opts.out_preset) {
        ensure!(
            (cadence_core::runtime::MIN_AUDIO_SAMPLE_RATE
                ..=cadence_core::runtime::MAX_AUDIO_SAMPLE_RATE)
                .contains(&opts.sample_rate),
            "Sample rate must be between {} and {} Hz",
            cadence_core::runtime::MIN_AUDIO_SAMPLE_RATE,
            cadence_core::runtime::MAX_AUDIO_SAMPLE_RATE
        );
        let preset = cadence_core::store::follow_link(out_preset)?;
        let preset_dir = preset.parent().filter(|p| !p.as_os_str().is_empty());
        // A linked preset is really elsewhere, under a full path. The samples can only be named
        // from there if theirs is written the same way.
        let out_samples = match &preset {
            Cow::Owned(_) => Cow::Owned(real_location(out_samples)?),
            Cow::Borrowed(_) => Cow::Borrowed(out_samples),
        };
        let out_samples = out_samples.as_ref();
        // Fail fast before rendering audio or creating output directories if sample locators would be non-portable.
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

        let mut library = if opts.sample_roots_only {
            SampleLibrary::from_roots_only(opts.extra_sample_dirs, Some(opts.source_project))
        } else {
            cadence_formats::samples::discover_samples_with_config(
                opts.extra_sample_dirs,
                Some(opts.source_project),
                &cadence_formats::config::load_user_config_default(),
            )
        };
        let full_score = project.compile_with_grooves(&base_flags, &[], grooves.clone())?;
        let loaded_samples = load_project_samples(&full_score, &mut library);
        if !loaded_samples.issues.is_empty() {
            let first = &loaded_samples.issues[0];
            bail!(
                "Source project '{}' has unavailable sample '{}': {}",
                opts.source_project.display(),
                first.rack_name,
                first.message
            );
        }

        let steps = project.arrangement_steps().max(1) as u64;

        let mut zones = Vec::with_capacity(voice_racks.len());
        voices.reserve(voice_racks.len());

        for (idx, (ch, &(midi, choke_group))) in voice_racks.iter().zip(mappings.iter()).enumerate()
        {
            let mut solo_flags = LiveFlags::default();
            solo_flags.solo_racks.insert(ch.id);
            let score = project.compile_with_grooves(&solo_flags, &[], grooves.clone())?;
            let (report, frames) = audio::render_schedule_f32(
                &[(0, &score)],
                0,
                steps,
                loaded_samples.bank.clone(),
                opts.sample_rate,
            )?;
            ensure!(
                report.racks.iter().all(|r| !r.clipped),
                "Voice '{}' clipped during render (reduce Rack Out gain in source project)",
                ch.name
            );

            let trimmed = extract_trimmed_voice_buffers(
                &frames,
                opts.sample_rate,
                ONSET_THRESHOLD,
                TAIL_THRESHOLD_DB,
                TAIL_FADE_MS,
                MONO_EPSILON,
            )
            .with_context(|| format!("Voice '{}' in {}", ch.name, opts.source_project.display()))?;
            let filename = format!("{:02}-{}.wav", idx + 1, slugify_voice(&ch.name));
            let wav_path = out_samples.join(&filename);
            let locator = portable_kit_locator(&wav_path, preset_dir)?;
            let meta = SampleMetadata {
                root_midi: midi,
                has_root: true,
                low_midi: Some(midi),
                high_midi: Some(midi),
                low_vel: Some(0),
                high_vel: Some(127),
                ..SampleMetadata::default()
            };
            let is_mono = trimmed.right.is_none();
            write_wav_with_metadata(
                &wav_path,
                &trimmed.left,
                trimmed.right.as_deref(),
                opts.sample_rate,
                WavFormat::Pcm16 { dither: false },
                &meta,
            )?;
            let bytes = std::fs::metadata(&wav_path)
                .with_context(|| format!("Reading written WAV metadata {}", wav_path.display()))?
                .len();
            total_bytes += bytes;

            let mut zone =
                RackZone::sample_pad((idx + 1) as u16, ch.name.clone(), midi, locator.clone());
            zone.choke_group = choke_group;
            zones.push(zone);
            voices.push(RenderedVoiceSummary {
                index: idx + 1,
                name: ch.name.clone(),
                midi,
                choke_group,
                channels: if is_mono { 1 } else { 2 },
                frames: trimmed.left.len(),
                peak: trimmed.peak,
                dc_abs: trimmed.dc_abs,
                wav_path,
                locator,
                bytes,
            });
        }

        let patch = RackPatch {
            kit_name: kit_name.clone(),
            zones,
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            panel_pins: Vec::new(),
        };
        patch.validate()?;
        let preset = RackPreset {
            version: RACK_PRESET_VERSION,
            name: kit_name.clone(),
            category: Some("Kit".into()),
            patch,
        };
        cadence_formats::presets::save_preset(&Destination::replacing(out_preset), &preset)?;
        preset_path = Some(out_preset.to_path_buf());
    }

    let mut synth_preset_path = None;
    let mut synth_zone_count = 0usize;
    let mut synth_pin_count = 0usize;
    let mut voice_presets = Vec::new();

    if !resolved_voices.is_empty() {
        let reference_score = project.compile_with_grooves(&LiveFlags::default(), &[], grooves)?;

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
            let mut synth_zones = Vec::with_capacity(resolved_voices.len());
            let mut post_dbs = Vec::with_capacity(resolved_voices.len());
            let mut per_voice_pins: Vec<(u16, &str, &[PanelPin])> =
                Vec::with_capacity(resolved_voices.len());

            for (idx, (rack, patch, midi, choke_group)) in resolved_voices.iter().enumerate() {
                let zone_id = (idx + 1) as u16;
                let mut zone = patch.zones[0].clone();
                zone.id = zone_id;
                zone.name = rack.name.clone();
                zone.low_midi = *midi;
                zone.high_midi = *midi;
                zone.set_root_midi(*midi);
                zone.choke_group = zone.choke_group.or(*choke_group);
                let ref_vel = voice_reference_velocity(&reference_score, rack.id);
                let post_db = zone.fold_channel_mix(
                    patch,
                    rack.out.gain,
                    rack.out.pan,
                    project.master.out.gain,
                    ref_vel,
                );
                synth_zones.push(zone);
                post_dbs.push(post_db);
                per_voice_pins.push((zone_id, rack.name.as_str(), &patch.panel_pins));
            }

            let (rack_lo, rack_hi) = RackParam::Gain.range();
            let mean_post_db = if post_dbs.is_empty() {
                0.0
            } else {
                post_dbs.iter().copied().sum::<f32>() / post_dbs.len() as f32
            };
            let raw_kit_gain = mean_post_db.clamp(rack_lo, rack_hi);
            let kit_gain_db = if raw_kit_gain.abs() < 1e-4 {
                0.0
            } else {
                raw_kit_gain
            };
            for (zone, post_db) in synth_zones.iter_mut().zip(post_dbs) {
                let rem = post_db - kit_gain_db;
                zone.gain_db = if rem.abs() < 1e-4 {
                    0.0
                } else {
                    rem.clamp(RackZone::MIN_GAIN_DB, RackZone::MAX_GAIN_DB)
                };
            }

            // Round-robin pick up to MAX_PANEL_PINS curated pins across all voices.
            let max_pin_depth = per_voice_pins
                .iter()
                .map(|(_, _, pins)| pins.len())
                .max()
                .unwrap_or(0);
            let mut panel_pins = Vec::with_capacity(MAX_PANEL_PINS);
            let mut seen_targets = HashSet::with_capacity(MAX_PANEL_PINS);
            'outer: for slot in 0..max_pin_depth {
                for &(zone_id, voice_name, pins) in &per_voice_pins {
                    if let Some(pin) = pins.get(slot) {
                        if let Some(remapped) = remap_pin_to_zone(pin, zone_id, voice_name) {
                            if seen_targets.insert(remapped.target) {
                                panel_pins.push(remapped);
                                if panel_pins.len() >= MAX_PANEL_PINS {
                                    break 'outer;
                                }
                            }
                        }
                    }
                }
            }

            let mut patch = RackPatch {
                kit_name: synth_kit_name.clone(),
                zones: synth_zones,
                gain_db: kit_gain_db,
                pan: 0.0,
                tune_semitones: 0.0,
                cutoff_hz: 20_000.0,
                resonance: 0.0,
                panel_pins,
            };
            patch.prune_invalid_pins();
            patch.validate()?;
            synth_zone_count = patch.zones.len();
            synth_pin_count = patch.panel_pins.len();

            let preset = RackPreset {
                version: RACK_PRESET_VERSION,
                name: synth_kit_name.clone(),
                category: Some("Kit".into()),
                patch,
            };
            cadence_formats::presets::save_preset(
                &Destination::replacing(out_synth_preset),
                &preset,
            )?;
            synth_preset_path = Some(out_synth_preset.to_path_buf());
        }

        if let Some(out_voices_dir) = opts.out_voices_dir {
            std::fs::create_dir_all(out_voices_dir).with_context(|| {
                format!(
                    "Creating voice preset output directory {}",
                    out_voices_dir.display()
                )
            })?;
            let kit_slug = slugify_voice(&kit_name);
            voice_presets.reserve(resolved_voices.len());
            let mut used_voice_slugs: HashSet<String> = HashSet::new();

            for (idx, (rack, patch, midi, _choke_group)) in resolved_voices.iter().enumerate() {
                let mut voice_rack = (*patch).clone();
                let zone = &mut voice_rack.zones[0];
                zone.id = 1;
                zone.low_midi = 0;
                zone.high_midi = 127;
                zone.set_root_midi(*midi);
                zone.choke_group = None;
                let ref_vel = voice_reference_velocity(&reference_score, rack.id);
                let post_db = zone.fold_channel_mix(
                    patch,
                    rack.out.gain,
                    rack.out.pan,
                    project.master.out.gain,
                    ref_vel,
                );
                let (rack_lo, rack_hi) = RackParam::Gain.range();
                let raw_rack_gain = post_db.clamp(rack_lo, rack_hi);
                let rack_gain_db = if raw_rack_gain.abs() < 1e-4 {
                    0.0
                } else {
                    raw_rack_gain
                };
                let rem = post_db - rack_gain_db;
                zone.gain_db = if rem.abs() < 1e-4 {
                    0.0
                } else {
                    rem.clamp(RackZone::MIN_GAIN_DB, RackZone::MAX_GAIN_DB)
                };
                voice_rack.kit_name.clear();
                voice_rack.gain_db = rack_gain_db;
                voice_rack.pan = 0.0;
                voice_rack.prune_invalid_pins();
                voice_rack.validate()?;

                let preset_name = format!("{kit_name} {}", rack.name);
                let base_slug = slugify_voice(&rack.name);
                let mut voice_slug = base_slug.clone();
                let mut suffix = 2usize;
                while !used_voice_slugs.insert(voice_slug.clone()) {
                    voice_slug = format!("{base_slug}-{suffix}");
                    suffix += 1;
                }
                let filename = format!("{kit_slug}-{voice_slug}.json");
                let voice_path = out_voices_dir.join(filename);
                let modules = voice_rack.zones[0].modules.len();
                let cables = voice_rack.zones[0].cables.len();
                let pins = voice_rack.panel_pins.len();

                let preset = RackPreset {
                    version: RACK_PRESET_VERSION,
                    name: preset_name.clone(),
                    category: Some("Drum".into()),
                    patch: voice_rack,
                };
                cadence_formats::presets::save_preset(
                    &Destination::replacing(&voice_path),
                    &preset,
                )?;
                voice_presets.push(ExportedVoicePreset {
                    index: idx + 1,
                    name: preset_name,
                    midi: *midi,
                    path: voice_path,
                    modules,
                    cables,
                    pins,
                });
            }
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

    #[test]
    fn non_ascii_pin_labels_keep_complete_characters() {
        let pin = PanelPin::cable(1, 1, "音色");
        assert_eq!(remap_pin_to_zone(&pin, 2, "BD").unwrap().label, "BD 音色");
        let pin = PanelPin::cable(1, 1, "BD · 音色");
        assert_eq!(remap_pin_to_zone(&pin, 2, "bd").unwrap().label, "BD · 音色");
    }

    #[test]
    fn combined_export_rejects_multi_zone_sources_before_writing_samples() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("project.json");
        let mut project = cadence_core::material::Project::empty();
        project
            .racks
            .push(Rack::voice(1, "Drums", RackPatch::default_synth_kit()));
        cadence_formats::project::save_document(
            &Destination::unused(&source),
            &project,
            &LiveFlags::default(),
        )
        .unwrap();
        let media = dir.path().join("audio");
        let result = render_kit(&KitRenderOptions {
            source_project: &source,
            out_samples: Some(&media),
            out_preset: Some(&dir.path().join("sampler.json")),
            out_synth_preset: Some(&dir.path().join("synth.json")),
            out_voices_dir: None,
            kit_name_override: None,
            sample_rate: 48_000,
            extra_sample_dirs: &[],
            sample_roots_only: true,
        });
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("1-zone Voice Rack"));
        assert!(!media.exists());
    }

    /// A song that links elsewhere sounds like the real one, grooves of its own included, and a
    /// kit saved through a link names its samples from where it really is, even if they are saved
    /// through another.
    #[cfg(unix)]
    #[test]
    fn a_kit_from_a_linked_song_uses_the_grooves_beside_the_real_one() {
        use cadence_core::filter_patterns::FilterEnvPreset;
        use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
        use cadence_core::mixer::{EffectDevice, EffectKind, FilterPatch};
        use cadence_core::music::NoteEvent;
        use std::fs;
        use std::os::unix::fs::symlink;

        let mut rack = Rack::voice(1, "Bass", RackPatch::default_synth());
        rack.chain.push(EffectDevice {
            id: 10,
            name: "Filter".into(),
            bypassed: false,
            kind: EffectKind::Filter(FilterPatch {
                env_pattern: 0,
                cutoff_hz: 180.0,
                env_amount: 1.0,
                ..FilterPatch::default()
            }),
        });
        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(1).unwrap();
        project.racks.push(rack);
        project.nodes = vec![Node::named(
            1,
            "Notes",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::degree(0, 1)],
            },
        )];
        let mut lane = Lane::new(1, "Main", 1);
        lane.placements.push(Placement::new(1, 1, 0, 16));
        project.lanes = vec![lane];

        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        for folder in ["real", "link", "shipped", "kits", "desk"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        let song = |folder: &str| root.join(folder).join("project.json");
        for folder in ["real", "shipped"] {
            cadence_formats::project::save_document(
                &Destination::unused(song(folder)),
                &project,
                &LiveFlags::default(),
            )
            .unwrap();
        }
        symlink(song("real"), song("link")).unwrap();
        cadence_formats::filter_grooves::save_filter_grooves_file(
            &root.join("real/filter_grooves.json"),
            &[FilterEnvPreset {
                id: 0,
                name: "Closed".into(),
                category: "Test".into(),
                resolution: 16,
                length: 16,
                steps: vec![0; 16],
                smooth_attack: false,
            }],
        )
        .unwrap();
        let kit = root.join("kits/kit.json");
        fs::write(&kit, "{}").unwrap();
        symlink(&kit, root.join("desk/kit.json")).unwrap();
        symlink(root.join("kits"), root.join("shelf")).unwrap();

        let sound = |folder: &str| {
            let samples = root.join("shelf").join(folder);
            let summary = render_kit(&KitRenderOptions {
                source_project: &song(folder),
                out_samples: Some(&samples),
                out_preset: Some(&root.join("desk/kit.json")),
                out_synth_preset: None,
                out_voices_dir: None,
                kit_name_override: None,
                sample_rate: 48_000,
                extra_sample_dirs: &[],
                sample_roots_only: true,
            })
            .unwrap();
            fs::read(&summary.voices[0].wav_path).unwrap()
        };
        let real = sound("real");
        assert_ne!(real, sound("shipped"), "the song's own grooves shape it");
        assert_eq!(real, sound("link"));
        let kit = fs::read_to_string(kit).unwrap();
        assert!(kit.contains("\"link/01-bass.wav\""), "{kit}");
    }

    #[test]
    fn portable_kit_locator_anchors_factory_samples_relativizes_and_rejects_absolute_paths() {
        // Anchors at `factory-samples/...` regardless of host prefix.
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

        // Traversal out of `factory-samples/` must NOT fool the anchor check.
        assert!(
            portable_kit_locator(
                Path::new("/Users/alice/factory-samples/../private/01-bd.wav"),
                None,
            )
            .is_err(),
            "path escaping factory-samples via .. without a shared base must fail"
        );

        // Clean relative paths outside `factory-samples/` stay portable forward-slashed.
        assert_eq!(
            portable_kit_locator(Path::new("./kits/my-kit/01-bd.wav"), None).unwrap(),
            "kits/my-kit/01-bd.wav"
        );

        // Absolute paths sharing a common ancestor with preset_dir produce clean relative paths.
        assert_eq!(
            portable_kit_locator(
                Path::new("/tmp/studio-kit/samples/01-bd.wav"),
                Some(Path::new("/tmp/studio-kit")),
            )
            .unwrap(),
            "samples/01-bd.wav"
        );
        assert_eq!(
            portable_kit_locator(
                Path::new("/tmp/studio-kit/rendered-kit/01-bd.wav"),
                Some(Path::new("/tmp/studio-kit/presets/kits")),
            )
            .unwrap(),
            "../../rendered-kit/01-bd.wav"
        );

        // Raw absolute paths outside `factory-samples/` with no portable base must be rejected.
        for (wav, base) in [
            (Path::new("/abs/outside/01-bd.wav"), None),
            (
                Path::new("/var/samples/01-bd.wav"),
                Some(Path::new("/etc/presets")),
            ),
            (
                Path::new("/abs/samples/01-bd.wav"),
                Some(Path::new("relative/presets")),
            ),
            (Path::new("../escaped/01-bd.wav"), None),
        ] {
            let err = portable_kit_locator(wav, base);
            assert!(
                err.is_err(),
                "expected non-portable rejection for wav={} base={base:?}, got {err:?}",
                wav.display()
            );
        }
    }
}
