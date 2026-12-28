//! Rack zone structural mutations (`apply_zone_*`).
use super::{compact_text, format_midi_note};
use crate::*;
use cadence_core::music::note_name;
use cadence_core::presets::RackPreset;
use cadence_core::rack::{
    ModuleKind, PitchTracking, RackPatch, RackTemplate, RackZone, TriggerMode, MAX_ZONES,
};

fn is_full_keyboard_zone(z: &RackZone) -> bool {
    z.low_midi == 0 && z.high_midi == 127
}

pub(crate) fn next_free_midi(rack: &RackPatch) -> u8 {
    for candidate in 36u8..=127 {
        if !rack
            .zones
            .iter()
            .any(|z| z.low_midi <= candidate && candidate <= z.high_midi)
        {
            return candidate;
        }
    }
    // When full-keyboard (`0..=127`) layer zones exist, allocate the next key not occupied by
    // any key-bounded pad/split zone instead of collapsing every added pad onto `MIDI 127`.
    for candidate in 36u8..=127 {
        if !rack
            .zones
            .iter()
            .filter(|z| !is_full_keyboard_zone(z))
            .any(|z| z.low_midi <= candidate && candidate <= z.high_midi)
        {
            return candidate;
        }
    }
    rack.zones
        .iter()
        .rfind(|z| !is_full_keyboard_zone(z))
        .map_or(36, |z| z.high_midi.saturating_add(1).min(127))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AddZoneTemplate {
    BlankSampler,
    SynthPad,
    BlankModular,
    BlankSynthKit,
}

fn default_synth_pad_zone(zone_id: u16, name: String, midi: u8) -> RackZone {
    let mut zone = RackPatch::default_synth()
        .zones
        .into_iter()
        .next()
        .unwrap_or_else(|| RackZone::blank_sample(zone_id, name.clone()));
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
    zone
}

impl App {
    pub(super) fn clone_rack_patch(&self, id: Id) -> Result<RackPatch> {
        Ok(self.voice_patch(id).context("Sound Rack missing")?.clone())
    }

    pub(crate) fn apply_zone_select(&mut self, rack: Option<Id>, query: &str) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack)?;
        let idx = self
            .voice_patch(id)
            .context("Sound Rack missing")?
            .find_zone(query)
            .with_context(|| format!("Zone '{query}' not found"))?;
        self.select_zone_index(id, idx, None);
        self.update_zone_tab_status(id);
        Ok(Outcome::default())
    }

    pub(crate) fn apply_zone_step(&mut self, rack: Option<Id>, delta: isize) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack)?;
        self.step_zone_cursor_for(id, delta);
        Ok(Outcome::default())
    }

    pub(crate) fn apply_zone_add(
        &mut self,
        rack_opt: Option<Id>,
        name: Option<String>,
        midi: Option<u8>,
        sample_path: Option<String>,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let rack = self.clone_rack_patch(id)?;
        ensure!(
            rack.zones.len() < MAX_ZONES,
            "Rack already has the maximum {MAX_ZONES} zones"
        );
        let zone_id = self.doc().zone_ids(id)?.allocate()?;
        let note = midi.unwrap_or_else(|| next_free_midi(&rack));
        RackZone::validate_midi_bounds(note, note, None)?;
        let zone_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                if let Some(path) = &sample_path {
                    Path::new(path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| compact_text(s, 24))
                        .unwrap_or_else(|| format!("Pad {}", rack.zones.len() + 1))
                } else {
                    format!("Pad {}", rack.zones.len() + 1)
                }
            });
        let mut zone = if let Some(path) = &sample_path {
            let mut z = RackZone::sample_pad(zone_id, zone_name.clone(), note, path.trim());
            self.load_and_apply_zone_sample(&mut z, Some(1), path, note, true, false)?;
            z
        } else {
            default_synth_pad_zone(zone_id, zone_name.clone(), note)
        };
        if let Some(explicit_midi) = midi {
            if zone.low_midi == zone.high_midi && zone.root_midi != explicit_midi {
                zone.set_midi_bounds(explicit_midi, explicit_midi, Some(explicit_midi));
            }
        }
        let zone_root = zone.root_midi;
        let new_idx = rack.zones.len();
        let out = self.commit(
            vec![Edit::AddRackZone {
                rack: id,
                zone,
                index: None,
            }],
            format!(
                "Added zone {}: {zone_name} ({})",
                new_idx + 1,
                format_midi_note(zone_root),
            ),
        )?;
        self.select_zone_index(id, new_idx, None);
        Ok(out)
    }

    pub(crate) fn add_rack_zone_template(
        &mut self,
        rack_id: Id,
        template: AddZoneTemplate,
    ) -> Result<Outcome> {
        let mut rack = self.clone_rack_patch(rack_id)?;
        if template == AddZoneTemplate::BlankSynthKit {
            let untouched_single_blank = rack.zones.len() == 1 && {
                let z = &rack.zones[0];
                let only_out =
                    z.modules.len() == 1 && matches!(z.modules[0].kind, ModuleKind::Out(_));
                let blank_sample = z.name == "Zone 1"
                    && z.modules.len() == 2
                    && z.modules
                        .iter()
                        .any(|m| matches!(&m.kind, ModuleKind::Sampler(s) if s.path.is_none()));
                only_out || blank_sample
            };
            let starter = RackPatch::default_synth_kit();
            if untouched_single_blank {
                let out = self.commit(
                    vec![Edit::ReplaceRackVoice {
                        id: rack_id,
                        voice: starter,
                    }],
                    "Seeded Blank Synth Kit (BD, SD, CH, OH)".into(),
                )?;
                self.select_zone_index(rack_id, 0, None);
                return Ok(out);
            }
            ensure!(
                rack.zones.len() + starter.zones.len() <= MAX_ZONES,
                "Rack needs {} free zone slots (maximum {MAX_ZONES} zones)",
                starter.zones.len()
            );
            let next_choke = rack
                .zones
                .iter()
                .filter_map(|z| z.choke_group)
                .max()
                .unwrap_or(0)
                .saturating_add(1)
                .max(1);
            let first_new_idx = rack.zones.len();
            let mut edits = Vec::with_capacity(starter.zones.len());
            let mut ids = self.doc().zone_ids(rack_id)?;
            for mut sz in starter.zones {
                sz.id = ids.allocate()?;
                sz.name = crate::unique_name(
                    &sz.name,
                    rack.zones.iter().map(|z| z.name.as_str()),
                    Some(RackZone::MAX_NAME_CHARS),
                );
                let midi_taken = rack
                    .zones
                    .iter()
                    .filter(|z| !is_full_keyboard_zone(z))
                    .any(|z| z.low_midi <= sz.root_midi && sz.root_midi <= z.high_midi);
                if midi_taken {
                    let note = next_free_midi(&rack);
                    sz.set_midi_bounds(note, note, Some(note));
                }
                if sz.choke_group.is_some() {
                    sz.choke_group = Some(next_choke);
                }
                rack.zones.push(sz.clone());
                edits.push(Edit::AddRackZone {
                    rack: rack_id,
                    zone: sz,
                    index: None,
                });
            }
            let out = self.commit(edits, "Added Blank Synth Kit zones (BD, SD, CH, OH)".into())?;
            self.select_zone_index(rack_id, first_new_idx, None);
            return Ok(out);
        }
        ensure!(
            rack.zones.len() < MAX_ZONES,
            "Rack already has the maximum {MAX_ZONES} zones"
        );
        let zone_id = self.doc().zone_ids(rack_id)?.allocate()?;
        let next_num = rack.zones.len() + 1;
        let is_pad_kit = rack.zones.iter().any(|z| z.low_midi == z.high_midi);
        let (zone, kind_label) = match template {
            AddZoneTemplate::BlankSampler => {
                let name = crate::unique_name(
                    &format!("Zone {next_num}"),
                    rack.zones.iter().map(|z| z.name.as_str()),
                    Some(RackZone::MAX_NAME_CHARS),
                );
                let mut z = RackZone::blank_sample(zone_id, name);
                if is_pad_kit {
                    let note = next_free_midi(&rack);
                    z.set_midi_bounds(note, note, Some(note));
                }
                (z, "Blank Sampler")
            }
            AddZoneTemplate::SynthPad => {
                let note = next_free_midi(&rack);
                let name = crate::unique_name(
                    &format!("Pad {next_num}"),
                    rack.zones.iter().map(|z| z.name.as_str()),
                    Some(RackZone::MAX_NAME_CHARS),
                );
                (default_synth_pad_zone(zone_id, name, note), "Synth Pad")
            }
            AddZoneTemplate::BlankModular => {
                let name = crate::unique_name(
                    &format!("Modular {next_num}"),
                    rack.zones.iter().map(|z| z.name.as_str()),
                    Some(RackZone::MAX_NAME_CHARS),
                );
                let mut z = RackPatch::from_template(RackTemplate::Modular)
                    .zones
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| RackZone::blank_sample(zone_id, name.clone()));
                z.id = zone_id;
                z.name = name;
                if is_pad_kit {
                    let note = next_free_midi(&rack);
                    z.set_midi_bounds(note, note, Some(note));
                }
                (z, "Blank Modular")
            }
            AddZoneTemplate::BlankSynthKit => unreachable!("handled above"),
        };
        let zname = zone.name.clone();
        let new_idx = rack.zones.len();
        let out = self.commit(
            vec![Edit::AddRackZone {
                rack: rack_id,
                zone,
                index: None,
            }],
            format!("Added {kind_label} zone '{zname}' (z{zone_id})"),
        )?;
        self.select_zone_index(rack_id, new_idx, None);
        Ok(out)
    }

    pub(crate) fn add_rack_zone_from_preset(
        &mut self,
        rack_id: Id,
        preset: RackPreset,
    ) -> Result<Outcome> {
        let preset_name = preset.name.clone();
        ensure!(
            preset.patch.zones.len() == 1,
            "Cannot append multi-zone preset '{preset_name}' as a single zone (use P Preset Browser on the Rack)"
        );
        let rack = self.clone_rack_patch(rack_id)?;
        ensure!(
            rack.zones.len() < MAX_ZONES,
            "Rack already has the maximum {MAX_ZONES} zones"
        );
        let mut zone = preset
            .patch
            .zones
            .into_iter()
            .next()
            .context("Preset has no zones")?;
        let zone_id = self.doc().zone_ids(rack_id)?.allocate()?;
        zone.id = zone_id;
        let zname = crate::unique_name(
            &compact_text(&preset_name, 28),
            rack.zones.iter().map(|z| z.name.as_str()),
            Some(RackZone::MAX_NAME_CHARS),
        );
        zone.set_name(&zname)?;
        if rack.zones.iter().any(|z| z.low_midi == z.high_midi) {
            let note = next_free_midi(&rack);
            zone.set_midi_bounds(note, note, Some(note));
            for m in &mut zone.modules {
                if let ModuleKind::Sampler(s) = &mut m.kind {
                    s.root_midi = note;
                }
            }
        }
        let has_samplers = zone
            .modules
            .iter()
            .any(|m| matches!(m.kind, ModuleKind::Sampler(_)));
        let new_idx = rack.zones.len();
        let mut out = self.commit(
            vec![Edit::AddRackZone {
                rack: rack_id,
                zone,
                index: None,
            }],
            format!("Added zone '{zname}' from preset '{preset_name}'"),
        )?;
        self.select_zone_index(rack_id, new_idx, None);
        if has_samplers {
            self.sync_loaded_samples();
            out.samples_changed = true;
        }
        Ok(out)
    }

    pub(crate) fn apply_zone_duplicate(
        &mut self,
        rack_opt: Option<Id>,
        name: Option<String>,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let rack = self.clone_rack_patch(id)?;
        ensure!(!rack.zones.is_empty(), "Rack has no zones");
        ensure!(
            rack.zones.len() < MAX_ZONES,
            "Rack already has the maximum {MAX_ZONES} zones"
        );
        let cur = self.active_zone_index(id, &rack);
        let mut dup = rack.zones[cur].clone();
        dup.id = self.doc().zone_ids(id)?.allocate()?;
        let new_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                crate::unique_name(
                    &format!("{} Copy", dup.name),
                    rack.zones.iter().map(|z| z.name.as_str()),
                    Some(RackZone::MAX_NAME_CHARS),
                )
            });
        dup.set_name(&new_name)?;
        if dup.low_midi == dup.high_midi {
            let free = next_free_midi(&rack);
            dup.set_midi_bounds(free, free, Some(free));
        }
        let new_idx = cur + 1;
        let out = self.commit(
            vec![Edit::AddRackZone {
                rack: id,
                zone: dup,
                index: Some(new_idx),
            }],
            format!("Duplicated zone → {}: {new_name}", new_idx + 1),
        )?;
        self.select_zone_index(id, new_idx, None);
        Ok(out)
    }

    pub(crate) fn apply_zone_remove(&mut self, rack_opt: Option<Id>) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let zone = self.active_rack_zone(id).context("Active zone missing")?.id;
        self.remove_rack_zone(id, zone)
    }

    pub(crate) fn apply_zone_set_sample(
        &mut self,
        rack_opt: Option<Id>,
        path: String,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let mut voice = self.clone_rack_patch(id)?;
        ensure!(!voice.zones.is_empty(), "Rack has no zones");
        let cur = self.active_zone_index(id, &voice);
        let trimmed = path.trim().to_string();
        let fallback_midi = voice.zones[cur].root_midi;
        let mod_id = Self::ensure_zone_sampler_module(&mut voice.zones[cur], None)?;
        self.load_and_apply_zone_sample(
            &mut voice.zones[cur],
            Some(mod_id),
            &trimmed,
            fallback_midi,
            true,
            false,
        )?;
        let zone_name = voice.zones[cur].name.clone();
        self.commit(
            vec![Edit::UpdateRackVoice { id, voice }],
            format!("Zone {zone_name} sample → {trimmed}"),
        )
    }

    pub(crate) fn apply_zone_load_preset(
        &mut self,
        rack_opt: Option<Id>,
        preset_spec: &str,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let preset = match preset_spec.trim().to_ascii_lowercase().as_str() {
            "blank" | "empty" => RackPreset::bare_default(RackTemplate::Sampler),
            _ => self.resolve_rack_preset(preset_spec)?,
        };
        self.replace_zone_from_preset(id, preset)
    }

    pub(crate) fn replace_zone_from_preset(
        &mut self,
        id: Id,
        preset: RackPreset,
    ) -> Result<Outcome> {
        let preset_name = preset.name.clone();
        ensure!(
            preset.patch.zones.len() == 1,
            "Cannot load multi-zone preset '{preset_name}' into a single zone · load it on the full Sound Rack"
        );
        let src_zone = preset
            .patch
            .zones
            .into_iter()
            .next()
            .context("Preset has no zones")?;
        let mut voice = self.clone_rack_patch(id)?;
        ensure!(!voice.zones.is_empty(), "Rack has no zones");
        let cur = self.active_zone_index(id, &voice);
        let zone = &mut voice.zones[cur];
        let has_samplers = src_zone
            .modules
            .iter()
            .any(|m| matches!(m.kind, ModuleKind::Sampler(_)));
        zone.voice = src_zone.voice;
        zone.modules = src_zone.modules;
        zone.cables = src_zone.cables;
        if zone.low_midi == zone.high_midi {
            for m in &mut zone.modules {
                if let ModuleKind::Sampler(s) = &mut m.kind {
                    s.root_midi = zone.root_midi;
                }
            }
        }
        let zone_name = zone.name.clone();
        voice.prune_invalid_pins();
        voice.validate()?;
        let out = self.commit(
            vec![Edit::UpdateRackVoice { id, voice }],
            format!("Loaded preset '{preset_name}' into zone {zone_name}"),
        )?;
        if has_samplers {
            let missing_count = self.assets().missing_in_rack(id);
            if missing_count > 0 {
                self.set_status(format!(
                    "Loaded preset '{preset_name}' into zone {zone_name} ({missing_count} missing sample{} — check Assets)",
                    if missing_count == 1 { "" } else { "s" }
                ));
            }
        }
        Ok(out)
    }

    pub(crate) fn apply_zone_import_folder(
        &mut self,
        rack_opt: Option<Id>,
        folder: String,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let imported = self.import_multisample_folder(&folder)?;
        let zone_count = imported.zones.len();
        let kit_name = imported.kit_name.clone();
        let mut voice = self.clone_rack_patch(id)?;
        voice.kit_name = kit_name.clone();
        voice.zones = imported.zones;
        voice.panel_pins.clear();
        voice.validate()?;
        let out = self.commit(
            vec![Edit::ReplaceRackVoice { id, voice }],
            format!("Imported {zone_count} zones from {kit_name}"),
        )?;
        self.select_zone_index(id, 0, None);
        Ok(out)
    }

    pub(crate) fn apply_zone_rename(
        &mut self,
        rack_opt: Option<Id>,
        name: String,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let zone = self.active_rack_zone(id).context("Rack has no zones")?.id;
        self.rename_zone(id, zone, &name)
    }

    pub(crate) fn rename_zone(&mut self, id: Id, zone: u16, name: &str) -> Result<Outcome> {
        let mut voice = self.clone_rack_patch(id)?;
        voice
            .zone_mut(zone)
            .context("Rack zone missing")?
            .set_name(name)?;
        self.commit(
            vec![Edit::UpdateRackVoice { id, voice }],
            format!("Renamed zone {zone} → {}", name.trim()),
        )
    }

    pub(crate) fn apply_zone_set_range(
        &mut self,
        rack_opt: Option<Id>,
        low_midi: u8,
        high_midi: u8,
        root_midi: Option<u8>,
    ) -> Result<Outcome> {
        RackZone::validate_midi_bounds(low_midi, high_midi, root_midi)?;
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let mut voice = self.clone_rack_patch(id)?;
        ensure!(!voice.zones.is_empty(), "Rack has no zones");
        let cur = self.active_zone_index(id, &voice);
        voice.zones[cur].set_midi_bounds(low_midi, high_midi, root_midi);
        let zone = &voice.zones[cur];
        let label = format!(
            "Zone {} range → {}..{} (root {})",
            zone.name,
            note_name(zone.low_midi),
            note_name(zone.high_midi),
            note_name(zone.root_midi)
        );
        self.commit(vec![Edit::UpdateRackVoice { id, voice }], label)
    }

    pub(crate) fn apply_zone_set_velocity(
        &mut self,
        rack_opt: Option<Id>,
        low_vel: f32,
        high_vel: f32,
    ) -> Result<Outcome> {
        RackZone::validate_velocity_bounds(low_vel, high_vel)?;
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let mut voice = self.clone_rack_patch(id)?;
        ensure!(!voice.zones.is_empty(), "Rack has no zones");
        let cur = self.active_zone_index(id, &voice);
        voice.zones[cur].set_vel_bounds(low_vel, high_vel);
        let zone = &voice.zones[cur];
        let label = format!(
            "Zone {} vel → {:.0}%..{:.0}%",
            zone.name,
            zone.low_vel * 100.0,
            zone.high_vel * 100.0
        );
        self.commit(vec![Edit::UpdateRackVoice { id, voice }], label)
    }

    pub(crate) fn apply_zone_set_choke(
        &mut self,
        rack_opt: Option<Id>,
        choke_group: Option<u8>,
    ) -> Result<Outcome> {
        let id = self.resolve_voice_rack_id(rack_opt)?;
        let mut voice = self.clone_rack_patch(id)?;
        ensure!(!voice.zones.is_empty(), "Rack has no zones");
        let cur = self.active_zone_index(id, &voice);
        voice.zones[cur].set_choke_group(choke_group)?;
        let zone_name = voice.zones[cur].name.clone();
        let label = format!(
            "Zone {zone_name} choke → {}",
            match choke_group {
                None => "None".into(),
                Some(g) => format!("Group {g}"),
            }
        );
        self.commit(vec![Edit::UpdateRackVoice { id, voice }], label)
    }
}
