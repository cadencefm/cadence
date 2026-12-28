//! Voice Rack creation, preset loading/saving, and sample/zone materialization.
use super::{load_preset_via_io, resolve_preset_file_path_with};
use crate::*;

impl App {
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
    pub(crate) fn load_and_apply_zone_sample(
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
        let owners = self.owners();
        let load_result = owners.assets.load_sample(owners.io, trimmed, force_reload);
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
            .io()
            .canonicalize(file_path)
            .unwrap_or_else(|_| file_path.to_path_buf());
        let asset_base = self.doc().asset_base();
        let canon_base = self
            .io()
            .canonicalize(asset_base)
            .unwrap_or_else(|_| asset_base.clone());
        if let Ok(rel) = canon
            .strip_prefix(asset_base)
            .or_else(|_| canon.strip_prefix(&canon_base))
        {
            return Ok(format!("./{}", rel.to_string_lossy().replace('\\', "/")));
        }
        if let Some(label) = self.assets().sample_label(&canon) {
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
        let files = self.assets().folder_samples(self.io().as_ref(), folder)?;
        let mut entries = Vec::with_capacity(files.len());
        for (stem, path) in files {
            let locator = self.portable_sample_locator(&path)?;
            let owners = self.owners();
            let sample = owners
                .assets
                .load_folder_sample(owners.io, &path, &locator)?;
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
        resolve_preset_file_path_with(self.io().as_ref(), self.doc().asset_base(), raw)
    }

    pub(crate) fn load_preset_from_io(&self, path: &Path) -> Result<RackPreset> {
        self.preset_in_project(load_preset_via_io(self.io().as_ref(), path)?, path)
    }

    pub(crate) fn selected_preset(&self, id: &str) -> Result<RackPreset> {
        let entry = self.presets().selected(id)?;
        self.preset_in_project(entry.to_preset(), &entry.path)
    }

    /// Explicit relative paths are anchored at the file that authored
    /// them. Portable library labels stay intact.
    pub(crate) fn preset_in_project(
        &self,
        mut preset: RackPreset,
        path: &Path,
    ) -> Result<RackPreset> {
        let mut parent = None;
        for (_, _, module) in preset.patch.sampler_modules_mut() {
            let Some(locator) = module.path.as_deref() else {
                continue;
            };
            if !locator.starts_with("./") && !locator.starts_with("../") {
                continue;
            }
            let base = match &parent {
                Some(dir) => dir,
                None => parent.insert(absolute_parent_with_io(self.io().as_ref(), path)?),
            };
            let source =
                crate::host_io::canonical_location(self.io().as_ref(), &base.join(locator));
            module.path = Some(
                document::relative_path(self.doc().asset_base(), &source).with_context(|| {
                    format!("Cannot address preset sample {locator} from the project")
                })?,
            );
        }
        Ok(preset)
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
            return self.load_preset_from_io(&path);
        }

        if let Some(entry) = self.presets().find(trimmed) {
            return self.preset_in_project(entry.to_preset(), &entry.path);
        }
        bail!(
            "Unknown Rack preset '{}' (available: {}; templates: synth, sampler, kit, modular, or a .json path)",
            trimmed,
            self.presets().names_hint(None)
        )
    }

    /// Apply any unified [`RackPreset`] onto Voice Rack `rack_id`, syncing loaded samples
    /// and surfacing any missing sample references non-fatally.
    pub(crate) fn apply_loaded_rack_preset(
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
        let owners = self.owners();
        owners
            .workspace
            .select_panel_slot(owners.doc.project(), rack_id, 0);
        if has_samplers {
            self.sync_loaded_samples();
            out.samples_changed = true;
            let missing_count = self.assets().missing_in_rack(rack_id);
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
    pub(crate) fn load_rack_preset(&mut self, rack_id: Id, spec: &str) -> Result<Outcome> {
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

    pub(crate) fn save_rack_preset_to_path(
        &mut self,
        rack_id: Id,
        preset_name: &str,
        category: Option<String>,
        path: &Path,
    ) -> Result<()> {
        let clean_name = drafts::form::validate_printable_name("Preset", preset_name, 80)?;
        let patch_ref = self
            .voice_patch(rack_id)
            .context("Selected Voice Rack is missing")?;
        let resolved_category = category
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .or_else(|| Some(Self::default_preset_category(patch_ref).into()));
        let parent = absolute_parent_with_io(self.io().as_ref(), path)?;
        let mut patch = patch_ref.clone();
        for (zone_id, mod_id, smp) in patch.sampler_modules_mut() {
            if let Some(locator) = smp.path.as_deref() {
                let key = cadence_core::rack::module_sample_key(rack_id, zone_id, mod_id);
                if let Some(next) = self.relativize_sample_locator(key, locator, &parent) {
                    smp.path = Some(next);
                }
            }
        }
        let preset = RackPreset {
            version: RACK_PRESET_VERSION,
            name: clean_name.clone(),
            category: resolved_category,
            patch,
        };
        self.io()
            .save_preset(path, &preset)
            .with_context(|| format!("Saving preset {}", path.display()))?;
        self.reload_presets();
        self.set_status(format!(
            "Saved Rack preset '{clean_name}' → {}",
            path.display()
        ));
        Ok(())
    }

    /// Save the active/focused Voice Rack as a standalone unified `RackPreset` JSON file.
    pub(crate) fn save_active_rack_preset(&mut self, path: &Path) -> Result<()> {
        let rack_id = self
            .active_voice_rack_id()
            .context("Select a Voice Rack to save an RackPreset")?;
        let _ = self.apply_save_preset(rack_id, path.to_path_buf())?;
        Ok(())
    }

    pub(crate) fn apply_save_preset(&mut self, rack: Id, path: PathBuf) -> Result<Outcome> {
        let name = self
            .voice_rack(rack)
            .context("Voice Rack missing")?
            .name
            .clone();
        self.save_rack_preset_to_path(rack, &name, None, &path)?;
        Ok(Outcome::default())
    }

    /// Single source of truth materializing any `SoundChoice` into a validated `RackPatch`.
    pub(crate) fn materialize_sound_choice(
        &mut self,
        sound: &workflow::SoundChoice,
        require_loaded: bool,
    ) -> Result<RackPatch> {
        let rack = match sound {
            workflow::SoundChoice::Template(tmpl) => RackPatch::from_template(*tmpl),
            workflow::SoundChoice::Preset(id) => self.selected_preset(id)?.patch,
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

    pub(crate) fn create_voice_rack(&mut self, name: String, voice: RackPatch) -> Result<Outcome> {
        let id = self.doc().fresh_ids(1)?[0];
        let had_no_voice_racks = self.doc().project().voice_racks().next().is_none();
        let out = self.commit(
            vec![Edit::CreateRack {
                rack: Rack::voice(id, name, voice),
            }],
            format!("Created Voice Rack {id}"),
        )?;
        if had_no_voice_racks {
            self.workspace_mut().promote_created_rack(RackRef::Rack(id));
        }
        self.open_rack(RackRef::Rack(id))?;
        Ok(out)
    }
}
