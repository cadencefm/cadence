//! Unified Instrument Preset Browser (`P` on Instrument deck) with live non-destructive preview,
//! category filtering (`All` / `Synth` / `Sampler` / `Drums` / `Kit` / `Modular`), universal `/` search,
//! live audition (`A`), and single-transaction undoable commit on `Enter` / zero-trace restore on `Esc`.
use super::*;
use crate::preview_browser::{FilterPicker, ProjectPreview};
use cadence_core::music::note_name;
use cadence_core::params::format_hz;
use cadence_core::presets::RackPreset;
use cadence_core::rack::{ModuleKind, RackPatch, RackTemplate};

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
    pub hints: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub(crate) struct PresetBrowserItem {
    pub id: String,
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
    pub category_idx: usize,
    pub list: FilterPicker<PresetBrowserItem>,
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

    fn filter(&self) -> impl Fn(&PresetBrowserItem, &str) -> bool + 'static {
        let category = self.active_category();
        move |item, query| {
            matches_preset_category(item, category)
                && (query.is_empty()
                    || matches_query(
                        query,
                        &format!(
                            "{} {} {} {}",
                            item.name, item.category, item.id, item.summary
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

    pub(super) fn replace_entries(&mut self, catalog: &PresetCatalog) {
        let selected = self.selected_item().map(|item| item.id.clone());
        self.list.entries = build_preset_browser_entries(catalog);
        if let Some(position) = selected.and_then(|id| {
            self.visible_indices()
                .into_iter()
                .position(|i| self.list.entries[i].id == id)
        }) {
            self.list.cursor = position;
        }
        self.clamp_cursor();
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
        let bare = RackPreset::bare_default(template);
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

/// Narrow outcome of loading the selected preset from the preset browser.
pub(in crate::controller) enum PresetLoadOutcome {
    Message(String),
    KeepTrial(String),
    InstallPreset(Id, Box<RackPreset>),
}

/// Narrow outcome of a keystroke in the preset browser.
pub(in crate::controller) enum PresetKeyOutcome {
    Done,
    Message(String),
    Preview,
    PlayOrStopPreview,
    Action(BrowserAction),
    Dismiss,
    ReloadPresets,
}

impl PresetBrowserState {
    pub(super) fn open(
        doc: &Document,
        workspace: &workspace::Workspace,
        assets: &AssetCatalogs,
        rack_id: Id,
    ) -> Result<Self> {
        let rack = doc
            .authored_project()
            .voice_rack(rack_id)
            .context("Select a Voice Rack before browsing presets")?;
        let patch = rack.voice_patch().context("Rack has no voice stage")?;
        let entries = build_preset_browser_entries(assets.presets());
        let cursor = entries
            .iter()
            .position(|entry| &entry.preset.patch == patch)
            .unwrap_or_default();
        Ok(Self {
            rack_id,
            rack_name: rack.name.clone(),
            session: ProjectPreview::capture(
                doc,
                OriginalPresetState {
                    patch: patch.clone(),
                    rack_ui: workspace.rack_checkpoint(rack_id),
                },
            ),
            category_idx: 0,
            list: FilterPicker::new(entries, cursor),
        })
    }

    pub(super) fn load(&self, doc: &Document) -> Result<PresetLoadOutcome> {
        let original = self.session.checked_original(doc)?;
        let Some(item) = self.selected_item() else {
            return Ok(PresetLoadOutcome::Message(
                "No matching preset · try a different filter".into(),
            ));
        };
        if item.preset.patch == original.patch {
            return Ok(PresetLoadOutcome::KeepTrial(format!(
                "Kept current patch on {}",
                self.rack_name
            )));
        }
        Ok(PresetLoadOutcome::InstallPreset(
            self.rack_id,
            Box::new(item.preset.clone()),
        ))
    }

    pub(super) fn select_category(&mut self, index: usize) -> bool {
        if index >= PRESET_CATEGORIES.len() {
            return false;
        }
        self.category_idx = index;
        self.list.cursor = 0;
        self.list.scroll_offset = None;
        self.clamp_cursor();
        true
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent) -> PresetKeyOutcome {
        use crate::commands::browser::PresetVerb;
        use crate::preview_browser::FilterListKeyOutcome;
        match self.list.handle_key(key, self.filter()) {
            FilterListKeyOutcome::Ignored => return PresetKeyOutcome::Done,
            FilterListKeyOutcome::SearchStarted => {
                return PresetKeyOutcome::Message("Filtering presets".into())
            }
            FilterListKeyOutcome::PreviewChanged => return PresetKeyOutcome::Preview,
            FilterListKeyOutcome::ToggleTransport => return PresetKeyOutcome::PlayOrStopPreview,
            FilterListKeyOutcome::CommitBrowser => {
                return PresetKeyOutcome::Action(BrowserAction::Load)
            }
            FilterListKeyOutcome::CancelBrowser => return PresetKeyOutcome::Dismiss,
            FilterListKeyOutcome::Unhandled => {}
        }
        match PresetVerb::resolve(key) {
            Some(direction @ (PresetVerb::PreviousCategory | PresetVerb::NextCategory)) => {
                let len = PRESET_CATEGORIES.len();
                let delta = if direction == PresetVerb::PreviousCategory {
                    len - 1
                } else {
                    1
                };
                if self.select_category((self.category_idx + delta) % len) {
                    PresetKeyOutcome::Preview
                } else {
                    PresetKeyOutcome::Done
                }
            }
            Some(PresetVerb::Reload) => PresetKeyOutcome::ReloadPresets,
            Some(PresetVerb::Save) => PresetKeyOutcome::Action(BrowserAction::Save),
            Some(PresetVerb::Audition) => PresetKeyOutcome::Action(BrowserAction::Audition),
            None => PresetKeyOutcome::Done,
        }
    }

    pub(crate) fn view(&self) -> PresetBrowserView {
        let pb = self;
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
                    is_original: item.preset.patch == pb.session.original().patch,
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
        PresetBrowserView {
            actions: vec![
                BrowserAction::Save,
                BrowserAction::Audition,
                BrowserAction::Load,
            ],
            rack_name: pb.rack_name.clone(),
            engine_label: "RACK",
            categories,
            active_category,
            all_categories: pb.category_idx == 0 || active_category.is_empty(),
            query: pb.list.query.clone(),
            searching: pb.list.searching(),
            live_preview_name: pb.session.previewed_name.clone(),
            preview_error: pb.session.preview_error.clone(),
            total_count: pb.list.entries.len(),
            items,
            cursor: pb.list.cursor,
            scroll_offset: pb.list.scroll_offset,
            selected_details,
            hints: Vec::new(),
        }
    }
}
