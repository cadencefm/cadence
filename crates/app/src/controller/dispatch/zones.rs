//! Plan structural changes against one addressed rack and its live zone identities.
use crate::document::{CoalesceKey, SongEdit};
use crate::workspace::RackEdit;
use crate::zones::{compact_text, format_midi_note};
use crate::*;
use cadence_core::music::note_name;
use cadence_core::presets::RackPreset;
use cadence_core::rack::{
    ModuleKind, PitchTracking, RackPatch, RackTemplate, RackZone, TriggerMode, MAX_ZONES,
};

fn is_full_keyboard_zone(z: &RackZone) -> bool {
    z.low_midi == 0 && z.high_midi == 127
}

const FIRST_PAD: u8 = 36;

pub(crate) fn next_free_midi(rack: &RackPatch) -> u8 {
    let pads = || rack.zones.iter().filter(|z| !is_full_keyboard_zone(z));
    (FIRST_PAD..=127)
        .find(|note| !pads().any(|zone| (zone.low_midi..=zone.high_midi).contains(note)))
        .unwrap_or_else(|| {
            pads()
                .next_back()
                .map_or(FIRST_PAD, |zone| zone.high_midi.saturating_add(1).min(127))
        })
}

fn map_pad(zone: &mut RackZone, note: u8) {
    zone.set_midi_bounds(note, note, Some(note));
    for module in &mut zone.modules {
        if let ModuleKind::Sampler(smp) = &mut module.kind {
            smp.root_midi = note;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AddZoneTemplate {
    BlankSampler,
    SynthPad,
    BlankModular,
    BlankSynthKit,
}

fn default_synth_pad_zone(zone_id: u16, name: String, midi: u8) -> Result<RackZone> {
    let mut zone = RackPatch::default_synth()
        .zones
        .into_iter()
        .next()
        .context("Synth template has no voice zone")?;
    let midi = midi.min(127);
    zone.id = zone_id;
    zone.name = name;
    zone.low_midi = midi;
    zone.high_midi = midi;
    zone.root_midi = midi;
    zone.voice.pitch_tracking = PitchTracking::Fixed;
    zone.voice.phase_reset = true;
    for m in &mut zone.modules {
        match &mut m.kind {
            ModuleKind::Vco(v) => {
                v.pitch_tracking = PitchTracking::Fixed;
                v.fixed_hz = cadence_core::dsp::midi_to_hz(f64::from(midi)) as f32;
            }
            ModuleKind::Env(e) => {
                e.trigger_mode = TriggerMode::OneShot;
                e.attack_ms = 0.5;
                e.decay_ms = 220.0;
                e.sustain = 0.0;
                e.release_ms = 40.0;
            }
            _ => {}
        }
    }
    Ok(zone)
}

/// An addressed structural edit. The caller may select a zone but cannot
/// acquire a mutable rack or choose how the result enters history.
pub(in crate::controller) enum ZoneEdit {
    Field {
        value: crate::zones::ParsedZoneField,
        repeat: Option<bool>,
    },
    Rename(String),
    Remove,
    Duplicate(Option<String>),
    Sample(String),
    Preset(String),
    Range(u8, u8, Option<u8>),
    Velocity(f32, f32),
}

pub(in crate::controller) enum ZoneAddition {
    Template(AddZoneTemplate),
    Pad {
        name: Option<String>,
        midi: Option<u8>,
        path: Option<String>,
    },
    Preset(String),
    Folder(String),
}

fn new_name(patch: &RackPatch, base: &str) -> String {
    crate::unique_name(
        base,
        patch.zones.iter().map(|z| z.name.as_str()),
        Some(RackZone::MAX_NAME_CHARS),
    )
}

fn single_zone(preset: RackPreset) -> Result<(String, RackZone)> {
    ensure!(
        preset.patch.zones.len() == 1,
        "Cannot use multi-zone preset '{}' as a single zone",
        preset.name
    );
    let zone = preset
        .patch
        .zones
        .into_iter()
        .next()
        .context("Preset has no zones")?;
    Ok((preset.name, zone))
}

impl Document {
    pub(super) fn add_voice_zone(
        &self,
        rack: Id,
        zone: RackZone,
        at: Option<usize>,
        label: String,
    ) -> Result<SongEdit> {
        let patch = self
            .authored_project()
            .voice_patch(rack)
            .context("Sound Rack missing")?;
        ensure!(
            patch.zones.len() < MAX_ZONES,
            "Rack already has the maximum {MAX_ZONES} zones"
        );
        zone.validate()?;
        let index = at.unwrap_or(patch.zones.len());
        Ok(SongEdit::new(
            vec![Edit::AddRackZone {
                rack,
                zone,
                index: at,
            }],
            label,
        )
        .rack(RackEdit::Zone(rack, index)))
    }

    pub(super) fn plan_zone_addition(
        &self,
        id: Id,
        addition: ZoneAddition,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<SongEdit> {
        let patch = self
            .authored_project()
            .voice_patch(id)
            .context("Sound Rack missing")?;
        let ordinal = patch.zones.len() + 1;
        let pad = patch
            .zones
            .iter()
            .any(|zone| zone.low_midi == zone.high_midi);
        let mut ids = self.zone_ids(id)?;
        let (zone, label) = match addition {
            ZoneAddition::Folder(folder) => {
                let imported = assets.import_multisample_folder(io, &folder)?;
                let label = format!(
                    "Imported {} zones from {}",
                    imported.zones.len(),
                    imported.kit_name
                );
                let mut voice = patch.clone();
                voice.kit_name = imported.kit_name;
                voice.zones = imported.zones;
                voice.panel_pins.clear();
                voice.validate()?;
                return Ok(
                    SongEdit::new(vec![Edit::ReplaceRackVoice { id, voice }], label)
                        .rack(RackEdit::Zone(id, 0)),
                );
            }
            ZoneAddition::Pad { name, midi, path } => {
                let note = midi.unwrap_or_else(|| next_free_midi(patch));
                RackZone::validate_midi_bounds(note, note, None)?;
                let name = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        Path::new(path.as_ref()?)
                            .file_stem()?
                            .to_str()
                            .filter(|s| !s.is_empty())
                            .map(|s| compact_text(s, 24))
                    })
                    .unwrap_or_else(|| format!("Pad {ordinal}"));
                let zone_id = ids.allocate()?;
                let mut zone = if let Some(path) = path {
                    let mut zone = RackZone::sample_pad(zone_id, name.clone(), note, path.trim());
                    assets.load_and_apply_zone_sample(io, &mut zone, &path, note, true, false)?;
                    zone
                } else {
                    default_synth_pad_zone(zone_id, name.clone(), note)?
                };
                if let Some(note) = midi {
                    map_pad(&mut zone, note);
                }
                let label = format!(
                    "Added zone {ordinal}: {name} ({})",
                    format_midi_note(zone.root_midi)
                );
                (zone, label)
            }
            ZoneAddition::Preset(spec) => {
                let (name, mut zone) = single_zone(assets.resolve_rack_preset(io, &spec)?)?;
                zone.id = ids.allocate()?;
                zone.set_name(new_name(patch, &compact_text(&name, 28)))?;
                if pad {
                    map_pad(&mut zone, next_free_midi(patch));
                }
                let label = format!("Added zone '{}' from preset '{name}'", zone.name);
                (zone, label)
            }
            ZoneAddition::Template(kind) => {
                let zone_id = ids.allocate()?;
                let (mut zone, kind_label) = match kind {
                    AddZoneTemplate::BlankSampler => (
                        RackZone::blank_sample(
                            zone_id,
                            new_name(patch, &format!("Zone {ordinal}")),
                        ),
                        "Blank Sampler",
                    ),
                    AddZoneTemplate::SynthPad => (
                        default_synth_pad_zone(
                            zone_id,
                            new_name(patch, &format!("Pad {ordinal}")),
                            next_free_midi(patch),
                        )?,
                        "Synth Pad",
                    ),
                    AddZoneTemplate::BlankModular => {
                        let mut zone = RackPatch::blank_modular()
                            .zones
                            .into_iter()
                            .next()
                            .context("Modular template has no voice zone")?;
                        zone.id = zone_id;
                        zone.name = new_name(patch, &format!("Modular {ordinal}"));
                        (zone, "Blank Modular")
                    }
                    AddZoneTemplate::BlankSynthKit => return self.seed_kit(id, patch),
                };
                if pad {
                    map_pad(&mut zone, next_free_midi(patch));
                }
                let label = format!("Added {kind_label} zone '{}' (z{zone_id})", zone.name);
                (zone, label)
            }
        };
        self.add_voice_zone(id, zone, None, label)
    }

    fn seed_kit(&self, id: Id, patch: &RackPatch) -> Result<SongEdit> {
        let starter = RackPatch::default_synth_kit();
        // Replacing is safe only for an untouched template. A custom patch
        // with a familiar name or module count still owns its settings.
        if patch == &RackPatch::blank_modular() || patch == &RackPatch::default_sampler() {
            return Ok(SongEdit::new(
                vec![Edit::ReplaceRackVoice { id, voice: starter }],
                "Seeded Blank Synth Kit (BD, SD, CH, OH)".into(),
            )
            .rack(RackEdit::Zone(id, 0)));
        }
        let first = patch.zones.len();
        ensure!(
            first + starter.zones.len() <= MAX_ZONES,
            "Rack needs {} free zone slots (maximum {MAX_ZONES} zones)",
            starter.zones.len()
        );
        let choke = (1..=cadence_core::rack::MAX_CHOKE_GROUPS)
            .find(|group| !patch.zones.iter().any(|z| z.choke_group == Some(*group)))
            .context("No free choke group for the kit")?;
        let mut edits = Vec::with_capacity(starter.zones.len());
        let mut ids = self.zone_ids(id)?;
        let mut candidate = patch.clone();
        for mut zone in starter.zones {
            zone.id = ids.allocate()?;
            zone.name = new_name(&candidate, &zone.name);
            if candidate.zones.iter().any(|z| {
                !is_full_keyboard_zone(z) && (z.low_midi..=z.high_midi).contains(&zone.root_midi)
            }) {
                map_pad(&mut zone, next_free_midi(&candidate));
            }
            if zone.choke_group.is_some() {
                zone.set_choke_group(Some(choke))?;
            }
            candidate.zones.push(zone.clone());
            edits.push(Edit::AddRackZone {
                rack: id,
                zone,
                index: None,
            });
        }
        Ok(
            SongEdit::new(edits, "Added Blank Synth Kit zones (BD, SD, CH, OH)".into())
                .rack(RackEdit::Zone(id, first)),
        )
    }

    pub(super) fn plan_zone_edit(
        &self,
        id: Id,
        zone_id: u16,
        change: ZoneEdit,
        drag: PointerDragSession,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<SongEdit> {
        let patch = self
            .authored_project()
            .voice_patch(id)
            .context("Sound Rack missing")?;
        let idx = patch
            .zones
            .iter()
            .position(|zone| zone.id == zone_id)
            .context("Zone missing")?;
        let source = &patch.zones[idx];
        let mut voice = patch.clone();
        let zone = &mut voice.zones[idx];
        let mut gesture = None;
        let label = match change {
            ZoneEdit::Field { value, repeat } => {
                let field = value.field();
                gesture = repeat.map(|repeat| {
                    (
                        drag.key(CoalesceKey::Zone {
                            rack: id,
                            zone: zone_id,
                            field,
                        }),
                        repeat,
                    )
                });
                value.write(zone)?
            }
            ZoneEdit::Rename(name) => {
                zone.set_name(&name)?;
                format!("Renamed zone {zone_id} → {}", zone.name)
            }
            ZoneEdit::Duplicate(name) => {
                let mut copy = source.clone();
                copy.id = self.zone_ids(id)?.allocate()?;
                let name = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| new_name(patch, &format!("{} Copy", source.name)));
                copy.set_name(&name)?;
                if copy.low_midi == copy.high_midi {
                    map_pad(&mut copy, next_free_midi(patch));
                }
                return self.add_voice_zone(
                    id,
                    copy,
                    Some(idx + 1),
                    format!("Duplicated zone → {}: {name}", idx + 2),
                );
            }
            ZoneEdit::Remove => {
                ensure!(
                    patch.zones.len() > 1,
                    "Cannot remove the last zone in a Rack"
                );
                let label = format!("Removed zone '{}' (z{zone_id})", source.name);
                return Ok(SongEdit::new(
                    vec![Edit::RemoveRackZone {
                        rack: id,
                        zone: zone_id,
                    }],
                    label,
                )
                .rack(RackEdit::Zone(id, idx)));
            }
            ZoneEdit::Sample(path) => {
                let root = zone.root_midi;
                assets.load_and_apply_zone_sample(io, zone, &path, root, true, false)?;
                format!("Zone {} sample → {}", zone.name, path.trim())
            }
            ZoneEdit::Preset(spec) => {
                let preset = match spec.trim().to_ascii_lowercase().as_str() {
                    "blank" | "empty" => RackPreset::bare_default(RackTemplate::Sampler),
                    _ => assets.resolve_rack_preset(io, &spec)?,
                };
                let (preset, src) = single_zone(preset)?;
                zone.voice = src.voice;
                zone.modules = src.modules;
                zone.cables = src.cables;
                if zone.low_midi == zone.high_midi {
                    let note = zone.root_midi;
                    map_pad(zone, note);
                }
                let name = zone.name.clone();
                voice.prune_invalid_pins();
                format!("Loaded preset '{preset}' into zone {name}")
            }
            ZoneEdit::Range(low, high, root) => {
                RackZone::validate_midi_bounds(low, high, root)?;
                zone.set_midi_bounds(low, high, root);
                format!(
                    "Zone {} range → {}..{} (root {})",
                    zone.name,
                    note_name(zone.low_midi),
                    note_name(zone.high_midi),
                    note_name(zone.root_midi)
                )
            }
            ZoneEdit::Velocity(low, high) => {
                RackZone::validate_velocity_bounds(low, high)?;
                zone.set_vel_bounds(low, high);
                format!(
                    "Zone {} vel → {:.0}%..{:.0}%",
                    zone.name,
                    zone.low_vel * 100.,
                    zone.high_vel * 100.
                )
            }
        };
        voice.validate()?;
        let plan = SongEdit::new(vec![Edit::UpdateRackVoice { id, voice }], label);
        Ok(match gesture {
            Some((key, repeat)) => plan.gesture(key, repeat),
            None => plan,
        })
    }
}
