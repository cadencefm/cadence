//! Unified Instrument Preset Browser (`P` on Instrument deck) with live non-destructive preview,
//! category filtering (`All` / `Synth` / `Sampler` / `Drums` / `Kit` / `Modular`), universal `/` search,
//! live audition (`A`), and single-transaction undoable commit on `Enter` / zero-trace restore on `Esc`.
use super::*;
use crate::preview_browser::{FilterListKeyOutcome, FilterListState, PreviewSession};
use cadence_core::music::note_name;
use cadence_core::params::format_hz;
use cadence_core::presets::InstrumentPreset;
use cadence_core::rack::{module_sample_key, ModuleKind, RackPatch, RackTemplate};

pub const PRESET_CATEGORIES: &[&str] = &["All", "Synth", "Sampler", "Drums", "Kit", "Modular"];

#[derive(Clone, Debug)]
pub struct PresetBrowserItemView {
    pub name: String,
    pub category: String,
    pub summary: String,
    pub is_original: bool,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct PresetBrowserView {
    pub rack_name: String,
    pub engine_label: &'static str,
    pub categories: Vec<(&'static str, bool)>,
    pub active_category: &'static str,
    pub all_categories: bool,
    pub query: String,
    pub searching: bool,
    pub live_preview_name: Option<String>,
    pub preview_error: Option<String>,
    pub total_count: usize,
    pub items: Vec<PresetBrowserItemView>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub selected_details: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct PresetBrowserItem {
    pub id: String,
    pub name: String,
    pub category: String,
    pub summary: String,
    pub preset: InstrumentPreset,
}

#[derive(Clone, Debug)]
pub(crate) struct OriginalPresetState {
    pub patch: RackPatch,
    pub rack_ui: RackUiState,
}

#[derive(Clone, Debug)]
pub(crate) struct PresetBrowserState {
    pub rack_id: Id,
    pub rack_name: String,
    pub session: PreviewSession<OriginalPresetState>,
    pub all_entries: Vec<PresetBrowserItem>,
    pub category_idx: usize,
    pub list: FilterListState,
}

fn matches_preset_category(item: &PresetBrowserItem, category: &str) -> bool {
    if category == "All" {
        return true;
    }
    let cat = item.category.trim().to_ascii_lowercase();
    let patch = &item.preset.patch;
    match category {
        "Synth" => {
            matches!(
                cat.as_str(),
                "synth" | "bass" | "lead" | "pad" | "acid" | "keys" | "pluck" | "arp"
            ) || (cat != "drum"
                && cat != "drums"
                && cat != "kit"
                && cat != "sampler"
                && patch.zones.len() == 1
                && patch.zones.first().is_some_and(|z| {
                    z.modules
                        .iter()
                        .any(|m| matches!(m.kind, ModuleKind::Vco(_)))
                }))
        }
        "Sampler" => {
            cat.contains("sampler")
                || cat.contains("sample")
                || (patch.zones.len() == 1
                    && patch.zones.first().is_some_and(|z| {
                        z.modules
                            .iter()
                            .any(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    }))
        }
        "Drums" => cat.contains("drum") || cat.contains("perc"),
        "Kit" => item.preset.is_kit(),
        "Modular" => {
            cat.contains("modular")
                || cat.contains("rack")
                || patch
                    .zones
                    .iter()
                    .any(|z| z.cables.len() >= 5 || z.modules.len() >= 6)
        }
        _ => cat == category.to_ascii_lowercase(),
    }
}

impl PresetBrowserState {
    pub(crate) fn active_category(&self) -> &'static str {
        PRESET_CATEGORIES
            .get(self.category_idx)
            .copied()
            .unwrap_or("All")
    }

    pub(crate) fn visible_indices_for_query(&self, raw_query: &str) -> Vec<usize> {
        let q = raw_query.trim();
        let cat = self.active_category();
        self.all_entries
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                matches_preset_category(item, cat)
                    && (q.is_empty()
                        || matches_query(
                            q,
                            &format!(
                                "{} {} {} {}",
                                item.name, item.category, item.id, item.summary
                            ),
                        ))
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn visible_indices(&self) -> Vec<usize> {
        self.visible_indices_for_query(&self.list.query)
    }

    pub(crate) fn selected_item(&self) -> Option<&PresetBrowserItem> {
        let vis = self.visible_indices();
        vis.get(self.list.cursor).map(|&idx| &self.all_entries[idx])
    }

    pub(crate) fn clamp_cursor(&mut self) {
        let count = self.visible_indices().len();
        self.list.clamp_cursor(count);
    }
}

fn summarize_rack_brief(patch: &RackPatch) -> String {
    if patch.zones.len() > 1 {
        let total_mods: usize = patch.zones.iter().map(|z| z.modules.len()).sum();
        return format!(
            "{} zones · {} mods · {}",
            patch.zones.len(),
            total_mods,
            format_hz(patch.cutoff_hz)
        );
    }
    let Some(zone) = patch.zones.first() else {
        return "Empty Rack".into();
    };
    let mut lead: Option<String> = None;
    for module in &zone.modules {
        match &module.kind {
            ModuleKind::Sampler(s) => {
                let src = s
                    .path
                    .as_deref()
                    .and_then(|raw| Path::new(raw).file_name().and_then(|n| n.to_str()))
                    .unwrap_or("(no sample)");
                lead = Some(format!("Sampler {src}"));
                break;
            }
            ModuleKind::Vco(v) => {
                lead = Some(v.waveform.label().to_string());
                break;
            }
            _ => {}
        }
    }
    let head = lead.unwrap_or_else(|| "Modular".into());
    let filt = zone
        .modules
        .iter()
        .find_map(|m| match &m.kind {
            ModuleKind::Filter(f) => Some(format!("{} {}", f.mode.label(), format_hz(f.cutoff_hz))),
            _ => None,
        })
        .unwrap_or_else(|| format_hz(patch.cutoff_hz));
    format!(
        "{head} · {filt} · {}m/{}c",
        zone.modules.len(),
        zone.cables.len()
    )
}

fn describe_rack_details(patch: &RackPatch) -> Vec<String> {
    let mut lines = vec![format!(
        "Rack: {} zone{} · bus {:+.1} dB · pan {:+.0}% · filter {}",
        patch.zones.len(),
        if patch.zones.len() == 1 { "" } else { "s" },
        patch.gain_db,
        patch.pan * 100.0,
        format_hz(patch.cutoff_hz),
    )];
    if !patch.panel_pins.is_empty() {
        let pin_labels: Vec<&str> = patch
            .panel_pins
            .iter()
            .take(5)
            .map(|p| p.label.as_str())
            .collect();
        lines.push(format!(
            "Pins ({}): {}",
            patch.panel_pins.len(),
            pin_labels.join(" · ")
        ));
    }
    if patch.zones.len() == 1 {
        if let Some(zone) = patch.zones.first() {
            let mod_list: Vec<String> = zone
                .modules
                .iter()
                .take(8)
                .map(|m| format!("{} ({})", m.name, m.kind.tag().label()))
                .collect();
            lines.push(format!(
                "Modules ({}): {}",
                zone.modules.len(),
                mod_list.join(" · ")
            ));
            lines.push(format!(
                "Patchbay: {} cable{} · voice {} · glide {:.0}ms",
                zone.cables.len(),
                if zone.cables.len() == 1 { "" } else { "s" },
                zone.voice.voice_mode.label(),
                zone.voice.glide_ms
            ));
            for m in zone.modules.iter().take(4) {
                match &m.kind {
                    ModuleKind::Vco(v) => lines.push(format!(
                        "{}: {} · {:+}st / {:+.0}c · lvl {:.0}%",
                        m.name,
                        v.waveform.label(),
                        v.tune_semitones,
                        v.fine_cents,
                        v.level * 100.0
                    )),
                    ModuleKind::Filter(f) => lines.push(format!(
                        "{}: {} · {} · res {:.0}%",
                        m.name,
                        f.mode.label(),
                        format_hz(f.cutoff_hz),
                        f.resonance * 100.0
                    )),
                    ModuleKind::Sampler(s) => lines.push(format!(
                        "{}: {} · root {}",
                        m.name,
                        s.path.as_deref().unwrap_or("(no sample)"),
                        note_name(zone.root_midi)
                    )),
                    _ => {}
                }
            }
        }
    } else {
        for zone in patch.zones.iter().take(6) {
            let tag = zone
                .modules
                .iter()
                .find(|m| {
                    matches!(
                        m.kind,
                        ModuleKind::Sampler(_) | ModuleKind::Vco(_) | ModuleKind::Noise(_)
                    )
                })
                .map_or("Modular", |m| m.kind.tag().label());
            lines.push(format!(
                "z{} {} · {}..{} · {} ({}m/{}c)",
                zone.id,
                zone.name,
                note_name(zone.low_midi),
                note_name(zone.high_midi),
                tag,
                zone.modules.len(),
                zone.cables.len()
            ));
        }
        if patch.zones.len() > 6 {
            lines.push(format!("… +{} more zones", patch.zones.len() - 6));
        }
    }
    lines
}

fn build_preset_browser_entries(
    presets: &cadence_core::presets::PresetCatalog,
) -> Vec<PresetBrowserItem> {
    let mut all_entries: Vec<PresetBrowserItem> = presets
        .entries()
        .iter()
        .map(|entry| PresetBrowserItem {
            id: entry.id.clone(),
            name: entry.name.clone(),
            category: entry.category.clone().unwrap_or_else(|| "Rack".to_string()),
            summary: summarize_rack_brief(&entry.patch),
            preset: entry.to_preset(),
        })
        .collect();
    all_entries.sort_by(|a, b| {
        a.category
            .to_ascii_lowercase()
            .cmp(&b.category.to_ascii_lowercase())
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });

    for &template in RackTemplate::ALL {
        let bare = InstrumentPreset::bare_default(template);
        if !all_entries
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(&bare.name))
        {
            all_entries.push(PresetBrowserItem {
                id: template.label().to_ascii_lowercase(),
                name: bare.name.clone(),
                category: template.label().to_string(),
                summary: summarize_rack_brief(&bare.patch),
                preset: bare,
            });
        }
    }
    all_entries
}

impl App {
    /// Open the unified Sound Rack Preset Browser for the focused/selected Voice Rack.
    pub(crate) fn open_preset_browser(&mut self) -> Result<Outcome> {
        let Some(rack_id) = self.active_voice_rack_id() else {
            self.status = "Select a Voice Rack first · 3 opens Sound Rack".into();
            return Ok(Outcome::default());
        };
        let rack = self
            .rack(rack_id)
            .context("Selected Voice Rack is missing")?;
        let voice = rack
            .voice
            .as_ref()
            .context("Selected Rack has no voice stage")?;
        let rack_name = rack.name.clone();
        let original_patch = voice.clone();
        let session = PreviewSession::capture(
            &self.doc,
            OriginalPresetState {
                patch: original_patch.clone(),
                rack_ui: *self.rack_ui_for(rack_id),
            },
        );

        let all_entries = build_preset_browser_entries(&self.assets.presets);

        let initial_cursor = all_entries
            .iter()
            .position(|e| e.preset.patch == original_patch)
            .unwrap_or(0);

        self.open_sheet_overlay(ActiveOverlay::PresetBrowser(Box::new(PresetBrowserState {
            rack_id,
            rack_name: rack_name.clone(),
            session,
            all_entries,
            category_idx: 0,
            list: FilterListState::new(initial_cursor),
        })));
        let out = self.apply_preset_browser_preview()?;
        self.status = format!(
            "Presets · {} (RACK) · ←/→ category · ↑/↓ preview · s save · R reload · A audition · Enter load · Esc restore",
            rack_name
        );
        Ok(out)
    }

    /// Open the File Hub Save tab pre-focused on row 3 (`Save Active Rack Preset`).
    pub(crate) fn open_save_preset_flow(&mut self) {
        self.open_file_hub(FileHubTab::Save);
        if let Some(hub) = self.overlays.any_file_hub_mut() {
            hub.cursor = 3;
        }
        self.status = "Save Rack Preset · Enter saves · e edits path · F Finder · Esc back".into();
    }

    /// Audition a musical note or focused zone on `rack_id`.
    /// Shared SPOT used by Sound Rack deck (`A` / Edit `A`) and Preset Browser (`A`).
    pub(crate) fn audition_rack_preview(&mut self, rack_id: Id) -> Result<Outcome> {
        let Some((rack_name, zone_count, zone_info)) = self.rack(rack_id).and_then(|rack| {
            let voice = rack.voice.as_ref()?;
            let info = voice.zones.first().map(|zone| {
                let has_synth_src = zone
                    .modules
                    .iter()
                    .any(|m| matches!(m.kind, ModuleKind::Vco(_) | ModuleKind::Noise(_)));
                let samplers: Vec<u16> = zone
                    .modules
                    .iter()
                    .filter_map(|m| matches!(m.kind, ModuleKind::Sampler(_)).then_some(m.id))
                    .collect();
                (zone.id, zone.root_midi, has_synth_src, samplers)
            });
            Some((rack.name.clone(), voice.zones.len(), info))
        }) else {
            return Ok(Outcome::default());
        };
        if zone_count > 1 {
            return self.audition_focused_zone(rack_id);
        }
        let Some((zone_id, zone_root_midi, has_synth_src, samplers)) = zone_info else {
            self.status = format!("{rack_name} has no zones to audition");
            return Ok(Outcome::default());
        };
        if !samplers.is_empty() && !has_synth_src {
            let any_loaded = samplers.iter().any(|&mid| {
                self.assets
                    .samples
                    .contains_key(&module_sample_key(rack_id, zone_id, mid))
            });
            if !any_loaded {
                self.status =
                    format!("{rack_name} has no loaded sample · Cmd/Ctrl+B opens Sample Browser");
                return Ok(Outcome::default());
            }
        }
        let midi = if !samplers.is_empty() && !has_synth_src {
            zone_root_midi
        } else {
            self.doc.project().root_midi.clamp(36, 72)
        };
        let preset_id = self
            .overlays
            .preset_browser()
            .and_then(|pb| pb.selected_item())
            .map(|item| item.id.clone());
        let label = format!("{rack_name} ({})", note_name(midi));
        self.toggle_rack_voice_preview(rack_id, Some(zone_id), preset_id, midi, 0.88, label)
    }

    /// Apply the currently highlighted preset non-destructively to the live audio engine,
    /// always branching from the untouched `original_project` snapshot so zone/module
    /// pruning during preview never leaks across previews or mutates the real document.
    pub(crate) fn apply_preset_browser_preview(&mut self) -> Result<Outcome> {
        let Some((rack_id, session, chosen)) = self.overlays.preset_browser().map(|pb| {
            (
                pb.rack_id,
                pb.session.clone(),
                pb.selected_item()
                    .map(|i| (i.name.clone(), i.preset.patch.clone())),
            )
        }) else {
            return Ok(Outcome::default());
        };
        let original_patch = &session.original_state.patch;
        let (target_name, target_patch) = match chosen {
            Some((name, patch)) => (Some(name), patch),
            None => (None, original_patch.clone()),
        };

        let previous = self.doc.project().clone();
        let is_original = target_patch == *original_patch;
        let preview_res = if is_original {
            session.restore_into(&mut self.doc)
        } else {
            self.doc.preview_rack_voice_from(
                &session.original_project,
                &session.original_flags,
                &session.original_compiled,
                rack_id,
                target_patch.clone(),
            )
        };
        match preview_res {
            Ok(()) => {
                let samples_changed =
                    document::sample_bindings_changed(&previous, self.doc.project());
                if samples_changed {
                    self.sync_loaded_samples();
                }
                self.sync_active_rack_ui(Some(rack_id));
                {
                    let ui = self.rack_ui_mut();
                    ui.zone_cursor = target_patch.clamp_zone_index(ui.zone_cursor);
                }
                self.clamp_rack_state(&target_patch);
                self.refresh_audio()?;
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.session.record_preview(is_original, target_name.clone());
                }
                if let Some(name) = target_name {
                    self.status =
                        format!("Previewing '{name}' · A audition · Enter load · Esc restore");
                }
                let mut out = Outcome {
                    changed: true,
                    samples_changed,
                    ..Outcome::default()
                };
                if self.has_preview_audition() {
                    out.merge(self.stop_preview_audition_silent());
                }
                Ok(out)
            }
            Err(err) => {
                let msg = format!("{err:#}");
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.session.record_error(msg.clone());
                }
                self.status = format!("Preview unavailable: {msg}");
                Ok(Outcome::default())
            }
        }
    }

    /// Cancel the Preset Browser, restoring the exact original `Project` (including all
    /// zone/module/cable modulations, parameter links, and macro bindings) + audio/sample state
    /// with ZERO undo stack entries and unchanged `dirty()` / `revision()`.
    pub(crate) fn cancel_preset_browser(&mut self) -> Result<Outcome> {
        let Some(pb) = self.overlays.take_preset_browser() else {
            return Ok(Outcome::default());
        };
        let previous = self.doc.project().clone();
        let orig = pb.session.consume_restore_into(&mut self.doc)?;
        self.sync_active_rack_ui(Some(pb.rack_id));
        *self.rack_ui_mut() = orig.rack_ui;
        let samples_changed = document::sample_bindings_changed(&previous, self.doc.project());
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.refresh_audio()?;
        self.status = format!("Preset preview cancelled · restored {}", pb.rack_name);
        let mut out = Outcome {
            changed: true,
            samples_changed,
            ..Outcome::default()
        };
        if self.has_preview_audition() {
            out.merge(self.stop_preview_audition_silent());
        }
        Ok(out)
    }

    /// Commit the highlighted preset as ONE single clean undoable transaction.
    pub(crate) fn commit_preset_browser(&mut self) -> Result<Outcome> {
        let Some(pb) = self.overlays.take_preset_browser() else {
            return Ok(Outcome::default());
        };
        let Some(selected) = pb.selected_item().cloned() else {
            self.open_sheet_overlay(ActiveOverlay::PresetBrowser(pb));
            self.status = "No matching preset · Esc clears filter".into();
            return Ok(Outcome::default());
        };
        let prev_preview = self.doc.project().clone();
        let orig = pb.session.consume_restore_into(&mut self.doc)?;
        self.sync_active_rack_ui(Some(pb.rack_id));
        *self.rack_ui_mut() = orig.rack_ui;

        if selected.preset.patch == orig.patch {
            let samples_changed =
                document::sample_bindings_changed(&prev_preview, self.doc.project());
            if samples_changed {
                self.sync_loaded_samples();
            }
            self.refresh_audio()?;
            self.status = format!("Kept current patch on {}", pb.rack_name);
            let mut out = Outcome {
                changed: true,
                samples_changed,
                ..Outcome::default()
            };
            if self.has_preview_audition() {
                out.merge(self.stop_preview_audition_silent());
            }
            return Ok(out);
        }

        let mut out = self.apply_loaded_rack_preset(pb.rack_id, selected.preset)?;
        if document::sample_bindings_changed(&prev_preview, self.doc.project()) {
            out.samples_changed = true;
        }
        if self.has_preview_audition() {
            out.merge(self.stop_preview_audition_silent());
        }
        Ok(out)
    }

    pub(super) fn handle_preset_browser(&mut self, key: KeyEvent) -> Result<Outcome> {
        let list_outcome = if let Some(pb) = self.overlays.preset_browser_mut() {
            let cat = pb.active_category();
            let entries = pb.all_entries.clone();
            pb.list.handle_key(key, |q| {
                let qt = q.trim();
                entries
                    .iter()
                    .filter(|item| {
                        matches_preset_category(item, cat)
                            && (qt.is_empty()
                                || matches_query(
                                    qt,
                                    &format!(
                                        "{} {} {} {}",
                                        item.name, item.category, item.id, item.summary
                                    ),
                                ))
                    })
                    .count()
            })
        } else {
            return Ok(Outcome::default());
        };

        match list_outcome {
            FilterListKeyOutcome::Ignored => return Ok(Outcome::default()),
            FilterListKeyOutcome::SearchStarted => {
                self.status = "Filter presets · Enter applies · Esc restores".into();
                return Ok(Outcome::default());
            }
            FilterListKeyOutcome::PreviewChanged => return self.apply_preset_browser_preview(),
            FilterListKeyOutcome::ToggleTransport => return self.toggle_play_or_stop_preview(),
            FilterListKeyOutcome::CommitBrowser => return self.commit_preset_browser(),
            FilterListKeyOutcome::CancelBrowser => return self.cancel_preset_browser(),
            FilterListKeyOutcome::Unhandled => {}
        }

        let repeat = key.kind == KeyEventKind::Repeat;
        match key.code {
            KeyCode::Left | KeyCode::BackTab => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    let len = PRESET_CATEGORIES.len();
                    pb.category_idx = (pb.category_idx + len - 1) % len;
                    pb.list.cursor = 0;
                    pb.clamp_cursor();
                }
                self.apply_preset_browser_preview()
            }
            KeyCode::Right | KeyCode::Tab => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.category_idx = (pb.category_idx + 1) % PRESET_CATEGORIES.len();
                    pb.list.cursor = 0;
                    pb.clamp_cursor();
                }
                self.apply_preset_browser_preview()
            }
            KeyCode::Char('R') if !repeat => {
                let prev_selected_id = self
                    .overlays
                    .preset_browser()
                    .and_then(|pb| pb.selected_item().map(|i| i.id.clone()));
                let count = self.reload_presets_with_status();
                let entries = build_preset_browser_entries(&self.assets.presets);
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.all_entries = entries;
                    if let Some(prev_id) = prev_selected_id {
                        let vis = pb.visible_indices();
                        if let Some(pos) = vis
                            .iter()
                            .position(|&idx| pb.all_entries[idx].id == prev_id)
                        {
                            pb.list.cursor = pos;
                        }
                    }
                    pb.clamp_cursor();
                }
                let out = self.apply_preset_browser_preview()?;
                self.status = format!(
                    "Reloaded {count} presets · ↑/↓ preview · s save · Enter load · Esc restore"
                );
                Ok(out)
            }
            KeyCode::Char('s') if !repeat => {
                let Some(rack_id) = self.overlays.preset_browser().map(|pb| pb.rack_id) else {
                    return Ok(Outcome::default());
                };
                let mut out = self.cancel_preset_browser()?;
                let wf_out = self.begin_workflow(WorkflowKind::SavePreset(rack_id))?;
                out.merge(wf_out);
                Ok(out)
            }
            KeyCode::Char('A') if !repeat => {
                let Some(rack_id) = self.overlays.preset_browser().map(|pb| pb.rack_id) else {
                    return Ok(Outcome::default());
                };
                self.audition_rack_preview(rack_id)
            }
            _ => Ok(Outcome::default()),
        }
    }

    pub fn preset_browser_view(&self) -> Option<PresetBrowserView> {
        let pb = self.overlays.preset_browser()?;
        let vis = pb.visible_indices();
        let items: Vec<PresetBrowserItemView> = vis
            .iter()
            .enumerate()
            .map(|(row_idx, &entry_idx)| {
                let item = &pb.all_entries[entry_idx];
                PresetBrowserItemView {
                    name: item.name.clone(),
                    category: item.category.clone(),
                    summary: item.summary.clone(),
                    is_original: item.preset.patch == pb.session.original_state.patch,
                    selected: row_idx == pb.list.cursor,
                }
            })
            .collect();
        let selected_details = pb
            .selected_item()
            .map(|item| describe_rack_details(&item.preset.patch))
            .unwrap_or_default();
        let categories = PRESET_CATEGORIES
            .iter()
            .enumerate()
            .map(|(idx, &label)| (label, idx == pb.category_idx))
            .collect();
        let active_category = pb.active_category();
        Some(PresetBrowserView {
            rack_name: pb.rack_name.clone(),
            engine_label: "RACK",
            categories,
            active_category,
            all_categories: pb.category_idx == 0 || active_category.is_empty(),
            query: pb.list.query.clone(),
            searching: pb.list.searching,
            live_preview_name: pb.session.previewed_name.clone(),
            preview_error: pb.session.preview_error.clone(),
            total_count: pb.all_entries.len(),
            items,
            cursor: pb.list.cursor,
            scroll_offset: pb.list.scroll_offset,
            selected_details,
        })
    }
}
