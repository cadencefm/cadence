//! Filter Groove Browser, fork-to-pattern and export-to-bank workflows.
//!
//! Mirrors Cadence's Instrument Preset Browser UX: `/` live search, category &
//! resolution/length/step-bar + coupled-ODE envelope preview, non-destructive live audio
//! preview while scrolling, single-transaction undoable commit on `Enter`, and zero-trace
//! restore on `Esc`.

use super::*;
use crate::preview_browser::{FilterPicker, ProjectPreview};
use cadence_core::dsp::RhythmicEnv;
use cadence_core::filter_patterns::FilterEnvPreset;
use cadence_core::mixer::EffectKind;

const GROOVE_BROWSER_PREVIEW_PPS: usize = 6;

#[derive(Clone, Debug)]
pub struct GrooveBrowserItemView {
    pub id: u8,
    pub name: String,
    pub category: String,
    pub resolution: u8,
    pub length: u8,
    pub smooth_attack: bool,
    pub summary: String,
    pub is_original: bool,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct GrooveBrowserPreview {
    pub id: u8,
    pub name: String,
    pub category: String,
    pub resolution: u8,
    pub length: u8,
    pub smooth_attack: bool,
    pub steps: Vec<f32>,
    pub env_curve: Vec<f32>,
    pub active_hits: usize,
    pub peak_velocity: u8,
    pub cycle_label: String,
    pub env_decay_ms: f32,
    pub env_amount: f32,
}

#[derive(Clone, Debug)]
pub struct GrooveBrowserView {
    pub actions: Vec<BrowserAction>,
    pub device_name: String,
    pub rack_name: String,
    pub bank_source: String,
    pub query: String,
    pub searching: bool,
    pub live_preview_name: Option<String>,
    pub preview_error: Option<String>,
    pub total_count: usize,
    pub items: Vec<GrooveBrowserItemView>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub selected_preview: Option<GrooveBrowserPreview>,
    pub hints: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OriginalGrooveState {
    env_pattern: u8,
    env_node_id: Option<Id>,
}

impl OriginalGrooveState {
    pub(crate) fn matches(self, pattern: u8) -> bool {
        self.env_pattern == pattern && self.env_node_id.is_none()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct GrooveBrowserState {
    pub device_id: Id,
    pub device_name: String,
    pub rack_name: String,
    pub session: ProjectPreview<OriginalGrooveState>,
    pub list: FilterPicker<FilterEnvPreset>,
}

fn groove_matches_query(item: &FilterEnvPreset, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let contour = if item.smooth_attack {
        "smooth wah ramp"
    } else {
        "punch snappy gate"
    };
    matches_query(
        q,
        &format!(
            "{:02} {} {} 1/{} {}st {}",
            item.id, item.name, item.category, item.resolution, item.length, contour
        ),
    )
}

impl GrooveBrowserState {
    pub(crate) fn visible_count(&self) -> usize {
        self.list.visible_count(groove_matches_query)
    }

    fn visible_indices(&self) -> Vec<usize> {
        self.list.visible_indices(groove_matches_query)
    }

    pub(crate) fn selected_item(&self) -> Option<&FilterEnvPreset> {
        self.list.selected(groove_matches_query)
    }
}

pub(crate) fn summarize_groove_brief(resolution: u8, length: u8, smooth_attack: bool) -> String {
    let atk = if smooth_attack { "Smooth" } else { "Punch" };
    format!("1/{resolution} · {length}st · {atk}")
}

fn format_cycle_duration(resolution: u8, length: u8) -> String {
    let len = u32::from(length.max(1));
    let res = u32::from(match resolution {
        8 | 16 | 32 => resolution,
        _ => 16,
    });
    if len.is_multiple_of(res) {
        let bars = len / res;
        format!("{bars} bar{}", if bars == 1 { "" } else { "s" })
    } else if (len * 4).is_multiple_of(res) {
        let beats = (len * 4) / res;
        format!("{beats} beat{}", if beats == 1 { "" } else { "s" })
    } else {
        format!("{len}/{res} bar")
    }
}

const FILTER_REQUIRED: &str = "Add a Filter effect before choosing a groove";

impl crate::Editor {
    /// Whether the focused detail deck is a rhythmic `Filter` insert effect.
    pub(crate) fn is_filter_effect_detail(&self, project: &Project) -> bool {
        if !self.deck_focused() {
            return false;
        }
        let Detail::Effect(id) = self.workspace().detail() else {
            return false;
        };
        project
            .device(id)
            .is_some_and(|(_, d)| matches!(d.kind, EffectKind::Filter(_)))
    }

    /// Resolve the most relevant `Filter` effect device: focused Effect deck →
    /// first Filter on `selected_rack` → first Filter anywhere across all racks.
    pub(crate) fn active_filter_device(&self, project: &Project) -> Option<Id> {
        if let Detail::Effect(id) = self.workspace().detail() {
            if project
                .device(id)
                .is_some_and(|(_, d)| matches!(d.kind, EffectKind::Filter(_)))
            {
                return Some(id);
            }
        }
        let on_selected = project
            .rack_chain(self.workspace().selection().rack())
            .unwrap_or_default();
        if let Some(dev) = on_selected
            .iter()
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
        {
            return Some(dev.id);
        }
        project
            .all_effects()
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
            .map(|d| d.id)
    }

    pub(in crate::controller) fn fork_active_filter_groove(
        &self,
        doc: &Document,
        assets: &AssetCatalogs,
    ) -> Result<SelectionEdit> {
        let project = doc.authored_project();
        let id = self
            .active_filter_device(project)
            .context(FILTER_REQUIRED)?;
        self.fork_filter_groove(doc, assets, id)
    }

    pub(in crate::controller) fn fork_filter_groove(
        &self,
        doc: &Document,
        assets: &AssetCatalogs,
        id: Id,
    ) -> Result<SelectionEdit> {
        let project = doc.authored_project();
        let (_, dev) = project.device(id).context(FILTER_REQUIRED)?;
        let EffectKind::Filter(filter) = dev.kind else {
            bail!(FILTER_REQUIRED);
        };
        let preset = match filter.env_node_id {
            Some(node) => {
                let name = project
                    .node(node)
                    .context("Groove source missing")?
                    .display_name();
                FilterEnvPreset::from_compiled(
                    filter.env_pattern,
                    format!("{name} Groove"),
                    "Custom",
                    project
                        .compile_filter_node(node)
                        .context("Active Filter node could not be compiled")?,
                )?
            }
            None => assets
                .filter_grooves()
                .get(filter.env_pattern)
                .context("Selected groove missing")?
                .clone(),
        };
        Ok(SelectionEdit::ForkGroove(id, Box::new(preset)))
    }
}

/// Narrow outcome of loading or forking the selected filter groove.
pub(in crate::controller) enum GrooveLoadOutcome {
    Message(String),
    KeepTrial(String),
    Select(SelectionEdit),
}

/// Narrow outcome of a keystroke in the groove browser.
pub(in crate::controller) enum GrooveKeyOutcome {
    Done,
    Message(String),
    Preview,
    PlayOrStopPreview,
    Action(BrowserAction),
    Dismiss,
    LoadGrooveBank,
}

impl GrooveBrowserState {
    pub(super) fn open(doc: &Document, assets: &AssetCatalogs, device_id: Id) -> Result<Self> {
        let project = doc.authored_project();
        let (owner, device) = project.device(device_id).context("Filter effect missing")?;
        let EffectKind::Filter(filter) = device.kind else {
            bail!("{} is not a Filter effect", device.name);
        };
        let entries = assets.filter_grooves().grooves().to_vec();
        let cursor = entries
            .iter()
            .position(|entry| entry.id == filter.env_pattern)
            .unwrap_or_default();
        Ok(Self {
            device_id,
            device_name: device.name.clone(),
            rack_name: workspace::mixer::label(project, owner).to_owned(),
            session: ProjectPreview::capture(
                doc,
                OriginalGrooveState {
                    env_pattern: filter.env_pattern,
                    env_node_id: filter.env_node_id,
                },
            ),
            list: FilterPicker::new(entries, cursor),
        })
    }

    pub(super) fn load(&self, doc: &Document, fork: bool) -> Result<GrooveLoadOutcome> {
        let original = self.session.checked_original(doc)?;
        let Some(selected) = self.selected_item() else {
            return Ok(GrooveLoadOutcome::Message(
                "No matching groove · try a different filter".into(),
            ));
        };
        if fork {
            return Ok(GrooveLoadOutcome::Select(SelectionEdit::ForkGroove(
                self.device_id,
                Box::new(selected.clone()),
            )));
        }
        if original.matches(selected.id) {
            return Ok(GrooveLoadOutcome::KeepTrial(format!(
                "Kept groove '{}' on {}",
                selected.name, self.device_name
            )));
        }
        Ok(GrooveLoadOutcome::Select(SelectionEdit::Groove(
            self.device_id,
            selected.id,
            selected.name.clone(),
        )))
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent) -> GrooveKeyOutcome {
        use crate::commands::browser::GrooveVerb;
        use crate::preview_browser::FilterListKeyOutcome;
        match self.list.handle_key(key, groove_matches_query) {
            FilterListKeyOutcome::Ignored => return GrooveKeyOutcome::Done,
            FilterListKeyOutcome::SearchStarted => {
                return GrooveKeyOutcome::Message("Filtering grooves".into())
            }
            FilterListKeyOutcome::PreviewChanged => return GrooveKeyOutcome::Preview,
            FilterListKeyOutcome::ToggleTransport => return GrooveKeyOutcome::PlayOrStopPreview,
            FilterListKeyOutcome::CommitBrowser => {
                return GrooveKeyOutcome::Action(BrowserAction::Load)
            }
            FilterListKeyOutcome::CancelBrowser => return GrooveKeyOutcome::Dismiss,
            FilterListKeyOutcome::Unhandled => {}
        }
        match GrooveVerb::resolve(key) {
            Some(GrooveVerb::Fork) => GrooveKeyOutcome::Action(BrowserAction::Fork),
            Some(GrooveVerb::Save) => GrooveKeyOutcome::Action(BrowserAction::Save),
            Some(GrooveVerb::LoadBank) => GrooveKeyOutcome::LoadGrooveBank,
            None => GrooveKeyOutcome::Done,
        }
    }

    pub(crate) fn view(&self, project: &Project, assets: &AssetCatalogs) -> GrooveBrowserView {
        let gb = self;
        let vis = gb.visible_indices();
        let orig = gb.session.original();
        let items: Vec<GrooveBrowserItemView> = vis
            .iter()
            .enumerate()
            .map(|(row_idx, &entry_idx)| {
                let g = &gb.list.entries[entry_idx];
                GrooveBrowserItemView {
                    id: g.id,
                    name: g.name.clone(),
                    category: g.category.clone(),
                    resolution: g.resolution,
                    length: g.length,
                    smooth_attack: g.smooth_attack,
                    summary: summarize_groove_brief(g.resolution, g.length, g.smooth_attack),
                    is_original: orig.matches(g.id),
                    selected: row_idx == gb.list.cursor,
                }
            })
            .collect();

        let (decay_ms, amount) = project
            .device(gb.device_id)
            .and_then(|(_, d)| match d.kind {
                EffectKind::Filter(fp) => Some((fp.env_decay_ms, fp.env_amount)),
                _ => None,
            })
            .unwrap_or((240.0, 2.0));
        let bpm = project.bpm.as_f64();

        let selected_preview = gb.selected_item().map(|g| {
            let compiled = g.compile();
            let env_curve =
                RhythmicEnv::preview(&compiled, decay_ms, bpm, GROOVE_BROWSER_PREVIEW_PPS);
            let steps = g.steps.iter().map(|&v| f32::from(v) / 127.0).collect();
            let active_hits = g.steps.iter().filter(|&&v| v > 0).count();
            let peak_velocity = g.steps.iter().copied().max().unwrap_or(0);
            GrooveBrowserPreview {
                id: g.id,
                name: g.name.clone(),
                category: g.category.clone(),
                resolution: g.resolution,
                length: g.length,
                smooth_attack: g.smooth_attack,
                steps,
                env_curve,
                active_hits,
                peak_velocity,
                cycle_label: format_cycle_duration(g.resolution, g.length),
                env_decay_ms: decay_ms,
                env_amount: amount,
            }
        });

        let bank_source = assets
            .filter_grooves()
            .source_path()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()))
            .map(str::to_string)
            .unwrap_or_else(|| {
                if assets.filter_grooves().is_empty() {
                    "No bank loaded".into()
                } else {
                    "Loaded bank".into()
                }
            });

        GrooveBrowserView {
            actions: vec![
                BrowserAction::Save,
                BrowserAction::Fork,
                BrowserAction::Load,
            ],
            device_name: gb.device_name.clone(),
            rack_name: gb.rack_name.clone(),
            bank_source,
            query: gb.list.query.clone(),
            searching: gb.list.searching(),
            live_preview_name: gb.session.previewed_name.clone(),
            preview_error: gb.session.preview_error.clone(),
            total_count: gb.list.entries.len(),
            items,
            cursor: gb.list.cursor,
            scroll_offset: gb.list.scroll_offset,
            selected_preview,
            hints: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
