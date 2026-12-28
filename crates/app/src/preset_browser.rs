//! Unified Instrument Preset Browser (`P` on Instrument deck) with live non-destructive preview,
//! category filtering (`All` / `Synth` / `Sampler` / `Drums` / `Kit` / `Modular`), universal `/` search,
//! live audition (`A`), and single-transaction undoable commit on `Enter` / zero-trace restore on `Esc`.
use super::*;
use crate::preview_browser::{FilterListKeyOutcome, FilterPicker, ProjectPreview};
use cadence_core::music::note_name;
use cadence_core::params::format_hz;
use cadence_core::presets::RackPreset;
use cadence_core::rack::{ModuleKind, RackPatch, RackTemplate};

/// The browser's filter tabs, in the order they are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PresetTab {
    #[default]
    All,
    Synth,
    Sampler,
    Drums,
    Kit,
    Modular,
}

impl PresetTab {
    pub(crate) const ALL: [Self; 6] = [
        Self::All,
        Self::Synth,
        Self::Sampler,
        Self::Drums,
        Self::Kit,
        Self::Modular,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Synth => "Synth",
            Self::Sampler => "Sampler",
            Self::Drums => "Drums",
            Self::Kit => "Kit",
            Self::Modular => "Modular",
        }
    }

    fn stepped(self, forward: bool) -> Self {
        let len = Self::ALL.len();
        let delta = if forward { 1 } else { len - 1 };
        Self::ALL[(self as usize + delta) % len]
    }
}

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
    pub actions: Vec<BrowserAction>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PresetIdentity {
    Catalog(String),
    Template(RackTemplate),
}

#[derive(Clone, Debug)]
pub(crate) struct PresetBrowserItem {
    pub id: PresetIdentity,
    pub name: String,
    pub category: String,
    pub summary: String,
    pub preset: RackPreset,
}

#[derive(Clone, Debug)]
pub(crate) struct OriginalPresetState {
    pub patch: RackPatch,
    pub rack_ui: crate::workspace::RackCheckpoint,
}

#[derive(Clone, Debug)]
pub(crate) struct PresetBrowserState {
    pub rack_id: Id,
    pub rack_name: String,
    pub session: ProjectPreview<OriginalPresetState>,
    pub tab: PresetTab,
    pub list: FilterPicker<PresetBrowserItem>,
}

fn matches_preset_tab(item: &PresetBrowserItem, tab: PresetTab) -> bool {
    let cat = item.category.trim().to_ascii_lowercase();
    let patch = &item.preset.patch;
    match tab {
        PresetTab::All => true,
        PresetTab::Synth => {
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
        PresetTab::Sampler => {
            cat.contains("sampler")
                || cat.contains("sample")
                || (patch.zones.len() == 1
                    && patch.zones.first().is_some_and(|z| {
                        z.modules
                            .iter()
                            .any(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    }))
        }
        PresetTab::Drums => cat.contains("drum") || cat.contains("perc"),
        PresetTab::Kit => item.preset.is_kit(),
        PresetTab::Modular => {
            cat.contains("modular")
                || cat.contains("rack")
                || patch
                    .zones
                    .iter()
                    .any(|z| z.cables.len() >= 5 || z.modules.len() >= 6)
        }
    }
}

impl PresetBrowserState {
    fn filter(&self) -> impl Fn(&PresetBrowserItem, &str) -> bool + 'static {
        let tab = self.tab;
        move |item, query| {
            matches_preset_tab(item, tab)
                && (query.is_empty()
                    || matches_query(
                        query,
                        &format!(
                            "{} {} {} {}",
                            item.name,
                            item.category,
                            match &item.id {
                                PresetIdentity::Catalog(id) => id.as_str(),
                                PresetIdentity::Template(template) => template.label(),
                            },
                            item.summary
                        ),
                    ))
        }
    }

    pub(crate) fn visible_count(&self) -> usize {
        self.list.visible_count(self.filter())
    }

    fn visible_indices(&self) -> Vec<usize> {
        self.list.visible_indices(self.filter())
    }

    pub(crate) fn selected_item(&self) -> Option<&PresetBrowserItem> {
        self.list.selected(self.filter())
    }

    pub(crate) fn clamp_cursor(&mut self) {
        let count = self.visible_count();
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

fn build_preset_browser_entries(app: &App) -> Result<Vec<PresetBrowserItem>> {
    let mut all_entries: Vec<PresetBrowserItem> = app
        .presets()
        .entries()
        .iter()
        .map(|entry| {
            Ok(PresetBrowserItem {
                id: PresetIdentity::Catalog(entry.id.clone()),
                name: entry.name.clone(),
                category: entry.category.clone().unwrap_or_else(|| "Rack".to_string()),
                summary: summarize_rack_brief(&entry.patch),
                preset: app.preset_in_project(entry.to_preset(), &entry.path)?,
            })
        })
        .collect::<Result<_>>()?;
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
        let bare = RackPreset::bare_default(template);
        if !all_entries
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(&bare.name))
        {
            all_entries.push(PresetBrowserItem {
                id: PresetIdentity::Template(template),
                name: bare.name.clone(),
                category: template.label().to_string(),
                summary: summarize_rack_brief(&bare.patch),
                preset: bare,
            });
        }
    }
    Ok(all_entries)
}

impl App {
    /// Open the unified Sound Rack Preset Browser for the focused/selected Voice Rack.
    pub(crate) fn open_preset_browser(&mut self) -> Result<Outcome> {
        let mut out = self.cancel_active_preview_browser()?;
        let Some(rack_id) = self.active_voice_rack_id() else {
            self.set_status("Select a Voice Rack before browsing presets");
            return Ok(out);
        };
        let rack = self
            .rack(rack_id)
            .context("Selected Voice Rack is missing")?;
        let voice = rack
            .voice_patch()
            .context("Selected Rack has no voice stage")?;
        let rack_name = rack.name.clone();
        let original_patch = voice.clone();
        let session = ProjectPreview::capture(
            self,
            OriginalPresetState {
                patch: original_patch.clone(),
                rack_ui: self.workspace().rack_checkpoint(rack_id),
            },
        );

        let all_entries = build_preset_browser_entries(self)?;

        let initial_cursor = all_entries
            .iter()
            .position(|e| e.preset.patch == original_patch)
            .unwrap_or(0);

        self.open_sheet_overlay(ActiveOverlay::PresetBrowser(Box::new(PresetBrowserState {
            rack_id,
            rack_name: rack_name.clone(),
            session,
            tab: PresetTab::default(),
            list: FilterPicker::new(all_entries, initial_cursor),
        })));
        out.merge(self.apply_preset_browser_preview()?);
        self.set_status(format!("Presets · {rack_name}"));
        Ok(out)
    }

    /// Open the File Hub Save tab pre-focused on row 3 (`Save Active Rack Preset`).
    pub(crate) fn open_save_preset_flow(&mut self) {
        self.open_file_hub(FileHubTab::Save);
        if let Some(hub) = self.overlays_mut().file_hub_mut() {
            hub.cursor = 3;
        }
        self.set_status("Save Rack Preset · choose a destination");
    }

    /// Apply the currently highlighted preset non-destructively to the live audio engine,
    /// always branching from the untouched `original_project` snapshot so zone/module
    /// pruning during preview never leaks across previews or mutates the real document.
    pub(crate) fn apply_preset_browser_preview(&mut self) -> Result<Outcome> {
        let Some((rack_id, session, chosen)) = self.overlays().preset_browser().map(|pb| {
            (
                pb.rack_id,
                pb.session.clone(),
                pb.selected_item()
                    .map(|i| (i.name.clone(), i.preset.patch.clone())),
            )
        }) else {
            return Ok(Outcome::default());
        };
        let base = session.checked_original(self.doc())?;
        let original_patch = &base.state.patch;
        let (target_name, target_patch) = match chosen {
            Some((name, patch)) => (Some(name), patch),
            None => (None, original_patch.clone()),
        };

        let previous = self.doc().project().clone();
        let is_original = target_patch == *original_patch;
        let preview_res = if is_original {
            self.restore_preview(&session)
        } else {
            self.preview_rack_voice(&base.document, rack_id, target_patch.clone())
        };
        match preview_res {
            Ok(()) => {
                let samples_changed =
                    document::sample_bindings_changed(&previous, self.doc().project());
                if samples_changed {
                    self.sync_loaded_samples();
                }
                self.workspace_mut()
                    .preview_rack_patch(base.state.rack_ui, &target_patch);
                self.refresh_audio()?;
                self.overlays_mut()
                    .record_preview(is_original, target_name.clone());
                if let Some(name) = target_name {
                    self.set_status(format!("Previewing '{name}'"));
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
                self.overlays_mut().record_preview_error(msg.clone());
                self.set_status(format!("Preview unavailable: {msg}"));
                Ok(Outcome::default())
            }
        }
    }

    /// Cancel the Preset Browser, restoring the exact original `Project` (including all
    /// zone/module/cable modulations, parameter links, and macro bindings) + audio/sample state
    /// with ZERO undo stack entries and unchanged `dirty()` / `revision()`.
    pub(crate) fn restore_preset_preview(&mut self, pb: PresetBrowserState) -> Result<Outcome> {
        let previous = self.doc().project().clone();
        let orig = self.end_preview(pb.session)?;
        self.workspace_mut().restore_rack_preview(orig.rack_ui);
        let samples_changed = document::sample_bindings_changed(&previous, self.doc().project());
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.refresh_audio()?;
        self.set_status(format!(
            "Preset preview cancelled · restored {}",
            pb.rack_name
        ));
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
        let Some(pb) = self.overlays_mut().take_preset_browser() else {
            return Ok(Outcome::default());
        };
        let Some(selected) = pb.selected_item().cloned() else {
            self.open_sheet_overlay(ActiveOverlay::PresetBrowser(pb));
            self.set_status("No matching preset · try a different filter");
            return Ok(Outcome::default());
        };
        let prev_preview = self.doc().project().clone();
        let orig = self.end_preview(pb.session)?;
        self.workspace_mut().restore_rack_preview(orig.rack_ui);

        if selected.preset.patch == orig.patch {
            let samples_changed =
                document::sample_bindings_changed(&prev_preview, self.doc().project());
            if samples_changed {
                self.sync_loaded_samples();
            }
            self.refresh_audio()?;
            self.set_status(format!("Kept current patch on {}", pb.rack_name));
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
        if document::sample_bindings_changed(&prev_preview, self.doc().project()) {
            out.samples_changed = true;
        }
        if self.has_preview_audition() {
            out.merge(self.stop_preview_audition_silent());
        }
        Ok(out)
    }

    pub(super) fn handle_preset_browser(&mut self, key: KeyEvent) -> Result<Outcome> {
        let list_outcome = if let Some(pb) = self.overlays_mut().preset_browser_mut() {
            pb.list.handle_key(key, pb.filter())
        } else {
            return Ok(Outcome::default());
        };

        match list_outcome {
            FilterListKeyOutcome::Ignored => return Ok(Outcome::default()),
            FilterListKeyOutcome::SearchStarted => {
                self.set_status("Filtering presets");
                return Ok(Outcome::default());
            }
            FilterListKeyOutcome::PreviewChanged => return self.apply_preset_browser_preview(),
            FilterListKeyOutcome::ToggleTransport => return self.toggle_play_or_stop_preview(),
            FilterListKeyOutcome::CommitBrowser => {
                return self.activate_browser_action(BrowserAction::Load)
            }
            FilterListKeyOutcome::CancelBrowser => return self.cancel_active_preview_browser(),
            FilterListKeyOutcome::Unhandled => {}
        }

        use crate::commands::browser::PresetVerb;
        match PresetVerb::resolve(key) {
            Some(direction @ (PresetVerb::PreviousCategory | PresetVerb::NextCategory)) => {
                if let Some(pb) = self.overlays_mut().preset_browser_mut() {
                    pb.tab = pb.tab.stepped(direction == PresetVerb::NextCategory);
                    pb.list.cursor = 0;
                    pb.clamp_cursor();
                }
                self.apply_preset_browser_preview()
            }
            Some(PresetVerb::Reload) => {
                let prev_selected_id = self
                    .overlays()
                    .preset_browser()
                    .and_then(|pb| pb.selected_item().map(|i| i.id.clone()));
                let count = self.reload_presets_with_status();
                let entries = build_preset_browser_entries(self)?;
                if let Some(pb) = self.overlays_mut().preset_browser_mut() {
                    pb.list.entries = entries;
                    if let Some(prev_id) = prev_selected_id {
                        let vis = pb.visible_indices();
                        if let Some(pos) = vis
                            .iter()
                            .position(|&idx| pb.list.entries[idx].id == prev_id)
                        {
                            pb.list.cursor = pos;
                        }
                    }
                    pb.clamp_cursor();
                }
                let out = self.apply_preset_browser_preview()?;
                self.set_status(format!("Reloaded {count} presets"));
                Ok(out)
            }
            Some(PresetVerb::Save) => self.activate_browser_action(BrowserAction::Save),
            Some(PresetVerb::Audition) => self.activate_browser_action(BrowserAction::Audition),
            None => Ok(Outcome::default()),
        }
    }

    pub fn preset_browser_view(&self) -> Option<PresetBrowserView> {
        let pb = self.overlays().preset_browser()?;
        let vis = pb.visible_indices();
        let items: Vec<PresetBrowserItemView> = vis
            .iter()
            .enumerate()
            .map(|(row_idx, &entry_idx)| {
                let item = &pb.list.entries[entry_idx];
                PresetBrowserItemView {
                    name: item.name.clone(),
                    category: item.category.clone(),
                    summary: item.summary.clone(),
                    is_original: item.preset.patch == pb.session.original().state.patch,
                    selected: row_idx == pb.list.cursor,
                }
            })
            .collect();
        let selected_details = pb
            .selected_item()
            .map(|item| describe_rack_details(&item.preset.patch))
            .unwrap_or_default();
        let categories = PresetTab::ALL
            .iter()
            .map(|&tab| (tab.label(), tab == pb.tab))
            .collect();
        Some(PresetBrowserView {
            actions: vec![
                BrowserAction::Save,
                BrowserAction::Audition,
                BrowserAction::Load,
            ],
            rack_name: pb.rack_name.clone(),
            engine_label: "RACK",
            categories,
            active_category: pb.tab.label(),
            all_categories: pb.tab == PresetTab::All,
            query: pb.list.query.clone(),
            searching: pb.list.searching(),
            live_preview_name: pb.session.previewed_name.clone(),
            preview_error: pb.session.preview_error.clone(),
            total_count: pb.list.entries.len(),
            items,
            cursor: pb.list.cursor,
            scroll_offset: pb.list.scroll_offset,
            selected_details,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::presets::PresetEntry;

    #[test]
    fn reloading_keeps_the_neutral_template_selected_when_a_catalog_id_matches() {
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        io.set_presets(PresetCatalog::from_entries(
            vec![],
            vec![PresetEntry {
                id: "synth".into(),
                name: "Summer".into(),
                category: None,
                path: "/virtual/synth.json".into(),
                patch: RackPatch::from_template(RackTemplate::Modular),
            }],
            vec![],
        ));
        let mut app =
            App::new_with_host_io(Project::demo(), "/virtual/song.json".into(), io).unwrap();
        app.open_preset_browser().unwrap();
        let browser = app.overlays_mut().preset_browser_mut().unwrap();
        let expected = PresetIdentity::Template(RackTemplate::Synth);
        assert!(browser
            .list
            .entries
            .iter()
            .any(|entry| entry.id == PresetIdentity::Catalog("synth".into())));
        browser.list.cursor = browser
            .list
            .entries
            .iter()
            .position(|entry| entry.id == expected)
            .unwrap();
        app.apply_preset_browser_preview().unwrap();
        app.press_keys(["R"]).unwrap();
        let selected = app
            .overlays()
            .preset_browser()
            .unwrap()
            .selected_item()
            .unwrap();
        assert_eq!(selected.id, expected);
        assert_eq!(selected.preset.patch, RackPatch::default_synth());
    }
}
