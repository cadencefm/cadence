//! Voice Rack creation, preset loading/saving, and sample/zone materialization.
use crate::rack::next_module_name;
use crate::*;
use cadence_core::rack::{
    cable_default_amount, format_cable_amount, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE,
    MAX_RESONATORS_PER_ZONE,
};

/// An explicit SavePreset action carries the target rack and destination together.
pub(crate) struct ExplicitPreset {
    rack: Id,
    path: PathBuf,
}

impl ExplicitPreset {
    pub(crate) fn into_parts(self) -> (Id, PathBuf) {
        (self.rack, self.path)
    }
}

impl DurableDocument<'_> {
    pub(crate) fn rack_preset(
        &self,
        rack: Id,
        label: Option<(&str, &str)>,
        parent: &Path,
    ) -> Result<RackPreset> {
        let voice = self
            .project()
            .voice_rack(rack)
            .context("Selected Voice Rack is missing")?;
        let patch = voice.voice_patch().context("Selected Rack has no voice")?;
        let (name, category) = label.unwrap_or((&voice.name, ""));
        let category = match category.trim() {
            "" => App::default_preset_category(patch),
            category => category,
        };
        let mut preset = RackPreset::new(name.trim(), Some(category.to_owned()), patch.clone());
        for (zone, module, sampler) in preset.patch.sampler_modules_mut() {
            if let Some(locator) = sampler.path.as_deref() {
                let key = cadence_core::rack::module_sample_key(rack, zone, module);
                if let Some(next) = self.relativize_sample_locator(key, locator, parent) {
                    sampler.path = Some(next);
                }
            }
        }
        preset.validate()?;
        Ok(preset)
    }
}

impl App {
    pub(super) fn apply_save_preset(&mut self, rack: Id, path: PathBuf) -> Result<Outcome> {
        self.save_explicit_preset(ExplicitPreset { rack, path })
    }

    /// Ensure `zone` has a `Sampler` module (returning `preferred` if it is a `Sampler`, else
    /// the first existing `Sampler`, else adding a new `Sampler` wired `Sampler -> Out.In`).
    pub(crate) fn ensure_zone_sampler_module(
        zone: &mut RackZone,
        preferred: Option<u16>,
    ) -> Result<u16> {
        if let Some(mid) = preferred {
            if zone
                .module(mid)
                .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            {
                return Ok(mid);
            }
        }
        if let Some(existing) = zone
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .map(|m| m.id)
        {
            return Ok(existing);
        }
        ensure!(
            zone.modules.len() < cadence_core::rack::MAX_MODULES_PER_ZONE,
            "Zone '{}' already has the maximum {} modules",
            zone.name,
            cadence_core::rack::MAX_MODULES_PER_ZONE
        );
        let mod_id = zone.next_module_id();
        let name = crate::rack::next_module_name(zone, ModuleKindTag::Sampler);
        zone.modules.push(RackModule::new(
            mod_id,
            name,
            ModuleKindTag::Sampler.default_kind(),
        ));
        if let Some(out_id) = zone.out_module().map(|m| m.id) {
            if zone.cables.len() < cadence_core::rack::MAX_CABLES_PER_ZONE {
                let cid = zone.next_cable_id();
                zone.cables
                    .push(PatchCable::new(cid, mod_id, out_id, InPort::In, 1.0));
            }
        }
        Ok(mod_id)
    }

    /// Single source of truth for loading a sample file and applying full RIFF `smpl` +
    /// 7-byte `inst` metadata onto a `RackZone`'s target (or first / newly-added) `Sampler` module.
    pub(super) fn load_and_apply_zone_sample(
        &mut self,
        zone: &mut RackZone,
        module_id: Option<u16>,
        path: &str,
        fallback_midi: u8,
        force_reload: bool,
        require_loaded: bool,
    ) -> Result<(u16, Option<Arc<SampleData>>)> {
        let trimmed = path.trim();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= 1024 && !trimmed.chars().any(char::is_control),
            "Sample path must be 1–1024 printable characters"
        );
        ensure!(
            !Path::new(trimmed).is_absolute(),
            "Sample path must be project-relative or a catalog label, not absolute ({trimmed})"
        );
        let sampler_id = Self::ensure_zone_sampler_module(zone, module_id)?;
        let load_result = self
            .assets
            .load_sample(self.io.as_ref(), trimmed, force_reload);
        match load_result {
            Ok(sample) => {
                let resolved_fallback = cadence_core::sampler::parse_filename_midi(&sample.name)
                    .or_else(|| cadence_core::sampler::parse_filename_midi(trimmed))
                    .unwrap_or(fallback_midi);
                zone.apply_sample_metadata(
                    Some(sampler_id),
                    trimmed.to_string(),
                    &sample.meta,
                    sample.frames,
                    resolved_fallback,
                );
                zone.validate()?;
                Ok((sampler_id, Some(sample)))
            }
            Err(err) if require_loaded => Err(err),
            Err(_) => {
                if let Some(ModuleKind::Sampler(smp)) =
                    zone.module_mut(sampler_id).map(|m| &mut m.kind)
                {
                    if smp.path.as_deref() != Some(trimmed) {
                        smp.path = Some(trimmed.to_string());
                        smp.sample_start = 0;
                        smp.sample_end = 0;
                        smp.loop_start = 0;
                        smp.loop_end = 0;
                    }
                }
                zone.validate()?;
                Ok((sampler_id, None))
            }
        }
    }

    /// Compute a portable relative (`./...` or `../...`) or catalog sample locator for a file on disk.
    pub(crate) fn portable_sample_locator(&self, file_path: &Path) -> Result<String> {
        let canon = self
            .host_io()
            .canonicalize(file_path)
            .unwrap_or_else(|_| file_path.to_path_buf());
        let asset_base = self.document().asset_base();
        let canon_base = self
            .host_io()
            .canonicalize(asset_base)
            .unwrap_or_else(|_| asset_base.clone());
        if let Ok(rel) = canon
            .strip_prefix(asset_base)
            .or_else(|_| canon.strip_prefix(&canon_base))
        {
            return Ok(format!("./{}", rel.to_string_lossy().replace('\\', "/")));
        }
        if let Some(label) = self.assets.sample_label(&canon) {
            return Ok(label);
        }
        if let Some(rel) = document::relative_path(&canon_base, &canon) {
            return Ok(rel);
        }
        bail!(
            "Sample {} is outside the project directory and sample roots",
            file_path.display()
        )
    }

    /// Scan an audio folder, read RIFF `inst`+`smpl` metadata (and filename pitches),
    /// and construct a validated key-split multi-zone `RackPatch`.
    pub(crate) fn import_multisample_folder(&mut self, folder: &str) -> Result<RackPatch> {
        let files = self.assets.folder_samples(self.io.as_ref(), folder)?;
        let mut entries = Vec::with_capacity(files.len());
        for (stem, path) in files {
            let locator = self.portable_sample_locator(&path)?;
            let sample = self
                .assets
                .load_folder_sample(self.io.as_ref(), &path, &locator)?;
            entries.push((stem, locator, sample.meta.clone(), sample.frames));
        }
        let mut rack = RackPatch::from_multisample_entries(&entries)?;
        let label = Path::new(folder.trim())
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Kit");
        rack.kit_name = label.chars().take(64).collect();
        rack.validate()?;
        Ok(rack)
    }

    /// Resolve a preset file path either directly or relative to the active project directory.
    pub(crate) fn resolve_preset_file_path(&self, raw: &str) -> Option<PathBuf> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        if self.io.is_file(&path) {
            return Some(path);
        }
        path.is_relative()
            .then(|| self.document().asset_base().join(path))
            .filter(|candidate| self.io.is_file(candidate))
    }

    /// Resolve a preset specification (bare template token, file path, or `PresetCatalog` entry)
    /// into a validated unified [`RackPreset`].
    pub(crate) fn resolve_rack_preset(&self, spec: &str) -> Result<RackPreset> {
        let trimmed = spec.trim();
        ensure!(!trimmed.is_empty(), "Preset name or path cannot be empty");

        for &tmpl in RackTemplate::ALL {
            if PresetCatalog::is_bare_default_token(tmpl, trimmed) {
                return Ok(RackPreset::bare_default(tmpl));
            }
        }
        if let Some(tmpl) = RackTemplate::parse(trimmed) {
            return Ok(RackPreset::bare_default(tmpl));
        }

        if let Some(path) = self.resolve_preset_file_path(trimmed) {
            return self.io.load_preset(&path);
        }

        if let Some(entry) = self.presets().find(trimmed) {
            return Ok(entry.to_preset());
        }
        bail!(
            "Unknown Rack preset '{}' (available: {}; templates: synth, sampler, kit, modular, or a .json path)",
            trimmed,
            self.presets().names_hint(None)
        )
    }

    /// Apply any unified [`RackPreset`] onto Voice Rack `rack_id`, syncing loaded samples
    /// and surfacing any missing sample references non-fatally.
    pub(super) fn apply_loaded_rack_preset(
        &mut self,
        rack_id: Id,
        preset: RackPreset,
    ) -> Result<Outcome> {
        let rack_name = self
            .voice_rack(rack_id)
            .context("Voice Rack missing")?
            .name
            .clone();
        preset.patch.validate()?;
        let preset_name = preset.name;
        let has_samplers = preset.patch.has_samplers();
        let mut out = self.commit(
            vec![Edit::ReplaceRackVoice {
                id: rack_id,
                voice: preset.patch,
            }],
            format!("Loaded Rack preset '{preset_name}' into {rack_name}"),
        )?;
        self.editor
            .focus_loaded_patch(self.playback.project(), rack_id);
        if has_samplers {
            self.sync_loaded_samples();
            out.samples_changed = true;
            let missing_count = self.assets.missing_in_rack(rack_id);
            if missing_count > 0 {
                self.set_status(format!(
                    "Loaded Rack preset '{preset_name}' into {rack_name} ({missing_count} missing sample{} — check Assets)",
                    if missing_count == 1 { "" } else { "s" }
                ));
            }
        }
        Ok(out)
    }

    /// Load an external `RackPreset` (by catalog name, bare template, or file path) onto `rack_id`.
    pub(super) fn load_rack_preset(&mut self, rack_id: Id, spec: &str) -> Result<Outcome> {
        ensure!(self.voice_rack(rack_id).is_some(), "Voice Rack missing");
        let preset = self.resolve_rack_preset(spec)?;
        self.apply_loaded_rack_preset(rack_id, preset)
    }

    pub(crate) fn default_preset_category(rack: &RackPatch) -> &'static str {
        if rack.zones.len() > 1 {
            "Kit"
        } else if rack.has_samplers() {
            "Sampler"
        } else if rack
            .zones
            .first()
            .is_some_and(|z| z.cables.len() >= 5 || z.modules.len() >= 6)
        {
            "Modular"
        } else {
            "Synth"
        }
    }

    /// Single source of truth materializing any `SoundChoice` into a validated `RackPatch`.
    pub(crate) fn materialize_sound_choice(
        &mut self,
        sound: &workflow::SoundChoice,
        require_loaded: bool,
    ) -> Result<RackPatch> {
        let rack = match sound {
            workflow::SoundChoice::Template(tmpl) => RackPatch::from_template(*tmpl),
            workflow::SoundChoice::Preset(spec) => self.resolve_rack_preset(spec)?.patch,
            workflow::SoundChoice::Sampler { path, .. } => {
                let mut rack = RackPatch::default_sampler();
                if let Some(path) = path.as_deref() {
                    if let Some(z0) = rack.zones.first_mut() {
                        self.load_and_apply_zone_sample(z0, None, path, 60, false, require_loaded)?;
                    }
                }
                rack
            }
            workflow::SoundChoice::Folder { path, label } => {
                let mut imported = self.import_multisample_folder(path)?;
                if !label.trim().is_empty() {
                    imported.kit_name = label.trim().chars().take(64).collect();
                }
                imported
            }
        };
        rack.validate()?;
        Ok(rack)
    }

    pub(super) fn create_voice_rack(&mut self, name: String, voice: RackPatch) -> Result<Outcome> {
        let id = self.document().fresh_ids(1)?[0];
        let had_no_voice_racks = self.project().voice_racks().next().is_none();
        let out = self.commit(
            vec![Edit::CreateRack {
                rack: Rack::voice(id, name, voice),
            }],
            format!("Created Voice Rack {id}"),
        )?;
        if had_no_voice_racks {
            self.editor.promote_created_rack(id);
        }
        self.open_rack(RackRef::Rack(id))?;
        Ok(out)
    }

    pub(super) fn apply_rack_add_module(
        &mut self,
        rack: Id,
        zone_id: u16,
        kind: ModuleKindTag,
        name: Option<String>,
    ) -> Result<Outcome> {
        ensure!(
            kind != ModuleKindTag::Out,
            "Each Rack zone already has a single mandatory Out module"
        );
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        ensure!(
            zone.modules.len() < MAX_MODULES_PER_ZONE,
            "Zone '{}' already has the maximum {MAX_MODULES_PER_ZONE} modules",
            zone.name
        );
        if kind == ModuleKindTag::Resonator {
            let res_count = zone
                .modules
                .iter()
                .filter(|m| m.kind.tag() == ModuleKindTag::Resonator)
                .count();
            ensure!(
                res_count < MAX_RESONATORS_PER_ZONE,
                "Zone '{}' already has the maximum {MAX_RESONATORS_PER_ZONE} Resonator modules",
                zone.name
            );
        }
        let mod_id = zone.next_module_id();
        let resolved_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| next_module_name(zone, kind));
        let module = RackModule::new(mod_id, resolved_name.clone(), kind.default_kind());
        let label = format!("Added {} '{}' (m{mod_id})", kind.label(), resolved_name);
        let out = self.commit(
            vec![Edit::AddRackModule {
                rack,
                zone: zone_id,
                module,
            }],
            label,
        )?;
        self.editor
            .reveal_added_module(self.playback.project(), rack, zone_id, mod_id);
        Ok(out)
    }

    pub(super) fn apply_rack_remove_module(
        &mut self,
        rack: Id,
        zone_id: u16,
        module_id: u16,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let m = zone
            .module(module_id)
            .with_context(|| format!("Module m{module_id} missing"))?;
        ensure!(
            m.kind.tag() != ModuleKindTag::Out,
            "Cannot delete the mandatory Out module"
        );
        let name = m.name.clone();
        let out = self.commit(
            vec![Edit::RemoveRackModule {
                rack,
                zone: zone_id,
                module: module_id,
            }],
            format!("Removed module '{name}' (m{module_id})"),
        )?;
        self.editor.reset_rack_controls(rack);
        Ok(out)
    }

    pub(super) fn apply_rack_rename_module(
        &mut self,
        rack: Id,
        zone_id: u16,
        module_id: u16,
        name: String,
    ) -> Result<Outcome> {
        let trimmed = name.trim().to_string();
        ensure!(!trimmed.is_empty(), "Module name cannot be empty");
        let label = format!("Renamed module m{module_id} → '{trimmed}'");
        self.commit(
            vec![Edit::RenameRackModule {
                rack,
                zone: zone_id,
                module: module_id,
                name: trimmed,
            }],
            label,
        )
    }

    pub(super) fn apply_rack_set_module_bypass(
        &mut self,
        rack: Id,
        zone_id: u16,
        module_id: u16,
        bypassed: bool,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let module = zone
            .module(module_id)
            .with_context(|| format!("Module m{module_id} missing"))?;
        ensure!(
            !(bypassed && !module.kind.tag().is_bypassable()),
            "Mandatory Out module '{}' cannot be bypassed",
            module.name
        );
        let name = module.name.clone();
        let verb = if bypassed { "Bypassed" } else { "Active" };
        self.commit(
            vec![Edit::SetRackModuleBypass {
                rack,
                zone: zone_id,
                module: module_id,
                bypassed,
            }],
            format!("{verb} {name}"),
        )
    }

    pub(super) fn apply_rack_set_zone_muted(
        &mut self,
        rack: Id,
        zone_id: u16,
        muted: bool,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let name = zone.name.clone();
        let verb = if muted { "Muted" } else { "Unmuted" };
        self.commit(
            vec![Edit::SetRackZoneMuted {
                rack,
                zone: zone_id,
                muted,
            }],
            format!("{verb} zone {name}"),
        )
    }

    pub(super) fn apply_rack_set_zone_solo(
        &mut self,
        rack: Id,
        zone_id: u16,
        solo: bool,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let name = zone.name.clone();
        let verb = if solo { "Soloed" } else { "Unsoloed" };
        self.commit(
            vec![Edit::SetRackZoneSolo {
                rack,
                zone: zone_id,
                solo,
            }],
            format!("{verb} zone {name}"),
        )
    }

    pub(super) fn apply_rack_connect_cable(
        &mut self,
        rack: Id,
        zone_id: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        amount: f32,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack).context("Sound Rack missing")?;
        let zone = patch
            .zone(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        ensure!(
            zone.cables.len() < MAX_CABLES_PER_ZONE,
            "Zone '{}' already has the maximum {MAX_CABLES_PER_ZONE} cables",
            zone.name
        );
        let from_m = zone
            .module(from_module)
            .with_context(|| format!("Source module m{from_module} missing"))?;
        ensure!(
            from_m.kind.tag().has_output(),
            "Module '{}' ({}) has no patchable output",
            from_m.name,
            from_m.kind.tag().label()
        );
        let to_m = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?;
        ensure!(
            to_m.kind.tag().accepts_in_port(to_port),
            "Module '{}' ({}) does not accept port '{}'",
            to_m.name,
            to_m.kind.tag().label(),
            to_port.slug()
        );
        let cable_id = zone.next_cable_id();
        let cable = PatchCable::new(cable_id, from_module, to_module, to_port, amount);
        let amt_str = format_cable_amount(to_m.kind.tag(), to_port, amount);
        let label = format!(
            "Patched {} → {}.{} ({amt_str})",
            from_m.name,
            to_m.name,
            to_port.slug()
        );
        let out = self.commit(
            vec![Edit::ConnectCable {
                rack,
                zone: zone_id,
                cable,
            }],
            label,
        )?;
        self.editor
            .focus_patchbay_cable(self.playback.project(), rack, zone_id, cable_id);
        Ok(out)
    }

    pub(super) fn apply_rack_disconnect_cable(
        &mut self,
        rack: Id,
        zone_id: u16,
        cable_id: u16,
    ) -> Result<Outcome> {
        let out = self.commit(
            vec![Edit::DisconnectCable {
                rack,
                zone: zone_id,
                cable: cable_id,
            }],
            format!("Cut cable c{cable_id}"),
        )?;
        if let Some(key) = self.shortcut_hint(crate::commands::StudioCommand::Undo) {
            self.feedback.append(&format!(" · {key} undoes"));
        }
        Ok(out)
    }

    /// Re-patch an existing cable's destination `(to_module, to_port)` in place, preserving its
    /// `cable_id` and every Quick Panel pin, Modulation, Control link, and Macro binding targeting it.
    pub(super) fn apply_rack_repatch_cable(
        &mut self,
        rack_id: Id,
        zone_id: u16,
        cable_id: u16,
        to_module: u16,
        to_port: InPort,
    ) -> Result<Outcome> {
        let mut voice = self
            .voice_patch(rack_id)
            .context("Sound Rack missing")?
            .clone();
        let zone = voice
            .zone_mut(zone_id)
            .with_context(|| format!("Zone z{zone_id} missing"))?;
        let existing = *zone
            .cable(cable_id)
            .with_context(|| format!("Cable c{cable_id} missing"))?;
        let from_module = existing.from_module;
        ensure!(
            !zone.cables.iter().any(|c| {
                c.id != cable_id
                    && c.from_module == from_module
                    && c.to_module == to_module
                    && c.to_port == to_port
            }),
            "Cable from m{from_module} → m{to_module}.{} already exists",
            to_port.slug()
        );
        let to_kind = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?
            .kind
            .tag();
        let old_to_kind = zone.module(existing.to_module).map(|m| m.kind.tag());
        let (lo, hi) = cadence_core::rack::cable_amount_range(to_kind, to_port);
        let next_amount = if (lo..=hi).contains(&existing.amount)
            && ((existing.to_port == to_port && old_to_kind == Some(to_kind))
                || (existing.to_port == InPort::In) == (to_port == InPort::In))
        {
            existing.amount
        } else {
            cable_default_amount(to_kind, to_port)
        };
        let from_name = zone
            .module(from_module)
            .map_or_else(|| format!("m{from_module}"), |m| m.name.clone());
        let to_name = zone
            .module(to_module)
            .map_or_else(|| format!("m{to_module}"), |m| m.name.clone());
        if let Some(c) = zone.cable_mut(cable_id) {
            c.to_module = to_module;
            c.to_port = to_port;
            c.amount = next_amount;
        }
        voice.validate()?;
        let out = self.commit(
            vec![Edit::UpdateRackVoice { id: rack_id, voice }],
            format!(
                "Re-patched c{cable_id} · {from_name} → {to_name}.{} ({})",
                to_port.slug(),
                format_cable_amount(to_kind, to_port, next_amount)
            ),
        )?;
        self.editor
            .focus_patchbay_cable(self.playback.project(), rack_id, zone_id, cable_id);
        Ok(out)
    }

    pub(super) fn apply_rack_pin_control(&mut self, rack: Id, pin: PanelPin) -> Result<Outcome> {
        let display = pin.label.clone();
        self.commit(
            vec![Edit::PinPanelControl {
                rack,
                pin,
                index: None,
            }],
            format!("Pinned '{display}' to Quick Panel"),
        )
    }

    pub(super) fn apply_rack_unpin_control(&mut self, rack: Id, index: usize) -> Result<Outcome> {
        let out = self.commit(
            vec![Edit::UnpinPanelControl { rack, index }],
            format!("Unpinned control #{} from Quick Panel", index + 1),
        )?;
        self.editor.reset_rack_controls(rack);
        Ok(out)
    }
}
