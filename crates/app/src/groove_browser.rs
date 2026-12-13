//! Filter Groove Browser, fork-to-pattern and export-to-bank workflows.
//!
//! Mirrors Cadence's Instrument Preset Browser UX: `/` live search, category &
//! resolution/length/step-bar + coupled-ODE envelope preview, non-destructive live audio
//! preview while scrolling, single-transaction undoable commit on `Enter`, and zero-trace
//! restore on `Esc`.
mod export;
use export::{GrooveContext, GrooveRequest, GrooveResult};
pub(crate) use export::{GrooveExport, GrooveSave};

use super::*;
use crate::confirmation::ApprovedGrooveExport;
use crate::preview_browser::{FilterListKeyOutcome, FilterPicker, ProjectPreview};
use cadence_core::dsp::RhythmicEnv;
use cadence_core::filter_patterns::{strip_groove_id_prefix, FilterEnvPreset};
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
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OriginalGrooveState {
    pub env_pattern: u8,
    pub env_node_id: Option<Id>,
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

fn summarize_groove_brief(resolution: u8, length: u8, smooth_attack: bool) -> String {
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

impl App {
    /// Whether the focused detail deck is a rhythmic `Filter` insert effect.
    pub(crate) fn is_filter_effect_detail(&self) -> bool {
        if !self.deck_focused() {
            return false;
        }
        let Detail::Effect(id) = self.detail() else {
            return false;
        };
        self.effect(id)
            .is_some_and(|(_, d)| matches!(d.kind, EffectKind::Filter(_)))
    }

    /// Resolve the most relevant `Filter` effect device: focused Effect deck →
    /// first Filter on `selected_rack` → first Filter anywhere across all racks.
    pub(crate) fn active_filter_device(&self) -> Option<Id> {
        if let Detail::Effect(id) = self.detail() {
            if self
                .effect(id)
                .is_some_and(|(_, d)| matches!(d.kind, EffectKind::Filter(_)))
            {
                return Some(id);
            }
        }
        let on_selected = self.rack_chain(self.selected_rack());
        if let Some(dev) = on_selected
            .iter()
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
        {
            return Some(dev.id);
        }
        self.doc
            .project()
            .all_effects()
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
            .map(|d| d.id)
    }

    /// Open the Filter Groove Browser for the active/focused Filter effect.
    pub(crate) fn open_groove_browser(&mut self) -> Result<Outcome> {
        let Some(device_id) = self.active_filter_device() else {
            self.feedback.show(FILTER_REQUIRED.into());
            return Ok(Outcome::default());
        };
        self.open_groove_browser_for(device_id)
    }

    /// Open the Filter Groove Browser targeting a specific `Filter` device ID.
    pub(crate) fn open_groove_browser_for(&mut self, device_id: Id) -> Result<Outcome> {
        let mut out = self.cancel_active_preview_browser()?;
        let Some((owner, dev)) = self.effect(device_id) else {
            self.feedback.show("Filter effect is missing".into());
            return Ok(out);
        };
        let EffectKind::Filter(patch) = dev.kind else {
            self.feedback
                .show(format!("{} is not a Filter effect", dev.name));
            return Ok(out);
        };
        let device_name = dev.name.clone();
        let rack_name = self.rack_name(owner).to_string();
        let original_env_pattern = patch.env_pattern;
        let original_env_node_id = patch.env_node_id;
        self.show_detail(Detail::Effect(device_id));
        let session = ProjectPreview::capture(
            &self.doc,
            OriginalGrooveState {
                env_pattern: original_env_pattern,
                env_node_id: original_env_node_id,
            },
        );

        let all_entries: Vec<FilterEnvPreset> = self.filter_grooves().grooves().to_vec();
        let initial_cursor = all_entries
            .iter()
            .position(|g| g.id == original_env_pattern)
            .unwrap_or(0);

        self.open_sheet_overlay(ActiveOverlay::GrooveBrowser(Box::new(GrooveBrowserState {
            device_id,
            device_name: device_name.clone(),
            rack_name,
            session,
            list: FilterPicker::new(all_entries, initial_cursor),
        })));
        out.merge(self.apply_groove_browser_preview()?);
        self.feedback
            .show(format!("Filter Grooves · {device_name}"));
        Ok(out)
    }

    fn groove_edit(&self, device: Id, pattern: u8) -> Result<Edit> {
        let (_, effect) = self
            .durable_document()
            .project()
            .device(device)
            .context("Effect missing")?;
        let EffectKind::Filter(mut patch) = effect.kind else {
            bail!("Effect #{device} is not a filter");
        };
        patch.env_pattern = pattern;
        patch.env_node_id = None;
        Ok(Edit::UpdateEffect {
            device,
            name: None,
            bypassed: None,
            kind: Some(EffectKind::Filter(patch)),
        })
    }

    pub(crate) fn apply_groove_browser_preview(&mut self) -> Result<Outcome> {
        let Some((device_id, session, chosen)) = self.overlays.groove_browser().map(|gb| {
            (
                gb.device_id,
                gb.session.clone(),
                gb.selected_item().map(|g| (g.id, g.name.clone())),
            )
        }) else {
            return Ok(Outcome::default());
        };
        let orig = session.checked_original(&self.doc)?;
        let is_original = chosen
            .as_ref()
            .is_none_or(|(id, _)| *id == orig.env_pattern && orig.env_node_id.is_none());

        let preview_res = if let Some((target_id, _)) = chosen.as_ref().filter(|_| !is_original) {
            self.doc
                .preview_edit(&self.assets, self.groove_edit(device_id, *target_id)?)
        } else {
            session.restore_into(&mut self.doc)
        };

        match preview_res {
            Ok(()) => {
                self.refresh_audio()?;
                self.overlays
                    .record_preview(is_original, chosen.as_ref().map(|(_, name)| name.clone()));
                if let Some((_, name)) = chosen {
                    self.feedback.show(format!("Previewing groove '{name}'"));
                }
                Ok(Outcome {
                    changed: true,
                    ..Outcome::default()
                })
            }
            Err(err) => {
                let msg = format!("{err:#}");
                self.overlays.record_preview_error(msg.clone());
                self.feedback
                    .show(format!("Groove preview unavailable: {msg}"));
                Ok(Outcome::default())
            }
        }
    }

    /// Cancel the Filter Groove Browser, restoring the exact original `Project` and audio state
    /// with ZERO undo stack entries and untouched `dirty()` / `revision()`.
    pub(crate) fn restore_groove_preview(&mut self, gb: GrooveBrowserState) -> Result<Outcome> {
        gb.session.consume_restore_into(&mut self.doc)?;
        self.refresh_audio()?;
        self.feedback.show(format!(
            "Groove preview cancelled · restored {}",
            gb.device_name
        ));
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Commit the highlighted bank groove as ONE single clean undoable transaction.
    pub(crate) fn commit_groove_browser(&mut self) -> Result<Outcome> {
        let Some(gb) = self.overlays.take_groove_browser() else {
            return Ok(Outcome::default());
        };
        let Some(selected) = gb.selected_item().cloned() else {
            self.open_sheet_overlay(ActiveOverlay::GrooveBrowser(gb));
            self.feedback
                .show("No matching groove · try a different filter".into());
            return Ok(Outcome::default());
        };
        let orig = gb.session.consume_restore_into(&mut self.doc)?;

        if selected.id == orig.env_pattern && orig.env_node_id.is_none() {
            self.refresh_audio()?;
            self.feedback.show(format!(
                "Kept groove '{}' on {}",
                selected.name, gb.device_name
            ));
            return Ok(Outcome {
                changed: true,
                ..Outcome::default()
            });
        }

        let edit = self.groove_edit(gb.device_id, selected.id)?;
        self.commit(
            vec![edit],
            format!("Filter '{}' groove → {}", gb.device_name, selected.name),
        )
    }

    /// Fork the currently highlighted groove inside the browser directly to an editable project Pattern.
    pub(crate) fn fork_from_groove_browser(&mut self) -> Result<Outcome> {
        let Some(gb) = self.overlays.take_groove_browser() else {
            return Ok(Outcome::default());
        };
        let Some(selected) = gb.selected_item().cloned() else {
            self.open_sheet_overlay(ActiveOverlay::GrooveBrowser(gb));
            self.feedback
                .show("No matching groove to fork · try a different filter".into());
            return Ok(Outcome::default());
        };
        gb.session.consume_restore_into(&mut self.doc)?;
        self.fork_preset_into_filter(gb.device_id, &selected)
    }

    pub(super) fn handle_groove_browser(&mut self, key: KeyEvent) -> Result<Outcome> {
        let list_outcome = if let Some(gb) = self.overlays.groove_browser_mut() {
            gb.list.handle_key(key, groove_matches_query)
        } else {
            return Ok(Outcome::default());
        };

        match list_outcome {
            FilterListKeyOutcome::Ignored => return Ok(Outcome::default()),
            FilterListKeyOutcome::SearchStarted => {
                self.feedback.show("Filtering grooves".into());
                return Ok(Outcome::default());
            }
            FilterListKeyOutcome::PreviewChanged => return self.apply_groove_browser_preview(),
            FilterListKeyOutcome::ToggleTransport => return self.toggle_play_or_stop_preview(),
            FilterListKeyOutcome::CommitBrowser => {
                return self.activate_browser_action(BrowserAction::Load)
            }
            FilterListKeyOutcome::CancelBrowser => return self.cancel_active_preview_browser(),
            FilterListKeyOutcome::Unhandled => {}
        }

        use crate::commands::browser::GrooveVerb;
        match GrooveVerb::resolve(key) {
            Some(GrooveVerb::Fork) => self.activate_browser_action(BrowserAction::Fork),
            Some(GrooveVerb::Save) => self.activate_browser_action(BrowserAction::Save),
            Some(GrooveVerb::LoadBank) => {
                let out = self.cancel_active_preview_browser()?;
                self.open_file_hub_for_groove_bank_load();
                Ok(out)
            }
            None => Ok(Outcome::default()),
        }
    }

    pub fn groove_browser_view(&self) -> Option<GrooveBrowserView> {
        let gb = self.overlays.groove_browser()?;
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
                    is_original: g.id == orig.env_pattern && orig.env_node_id.is_none(),
                    selected: row_idx == gb.list.cursor,
                }
            })
            .collect();

        let (decay_ms, amount) = self
            .effect(gb.device_id)
            .and_then(|(_, d)| match d.kind {
                EffectKind::Filter(fp) => Some((fp.env_decay_ms, fp.env_amount)),
                _ => None,
            })
            .unwrap_or((240.0, 2.0));
        let bpm = self.doc.project().bpm.as_f64();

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

        let bank_source = self
            .filter_grooves()
            .source_path()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()))
            .map(str::to_string)
            .unwrap_or_else(|| {
                if self.filter_grooves().is_empty() {
                    "No bank loaded".into()
                } else {
                    "Loaded bank".into()
                }
            });

        Some(GrooveBrowserView {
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
        })
    }

    // ─── Fork Bank Groove → Editable Project Pattern ─────────────────────────

    /// Fork the active Filter's groove into an editable project `Pattern` and bind
    /// `Filter.env_node_id = Some(new_id)` in ONE atomic `Document::commit` step.
    pub(crate) fn fork_active_filter_groove(&mut self) -> Result<Outcome> {
        let Some(device_id) = self.active_filter_device() else {
            self.feedback.show(FILTER_REQUIRED.into());
            return Ok(Outcome::default());
        };
        self.fork_filter_groove_to_pattern(device_id)
    }

    pub(crate) fn fork_filter_groove_to_pattern(&mut self, device_id: Id) -> Result<Outcome> {
        let (_, dev) = self.effect(device_id).context("Filter effect missing")?;
        let EffectKind::Filter(fp) = dev.kind else {
            bail!("{} is not a Filter effect", dev.name);
        };
        let preset = match fp.env_node_id {
            None => self.filter_grooves().preset(fp.env_pattern),
            Some(nid) => {
                let compiled = self
                    .doc
                    .project()
                    .compile_filter_node(nid)
                    .context("Active Filter node could not be compiled")?;
                let node_name = self
                    .node(nid)
                    .map_or_else(|| format!("Node {nid}"), Node::display_name);
                FilterEnvPreset::from_compiled(
                    fp.env_pattern,
                    format!("{node_name} Groove"),
                    "Custom",
                    compiled,
                )?
            }
        };
        self.fork_preset_into_filter(device_id, &preset)
    }

    fn fork_preset_into_filter(
        &mut self,
        device_id: Id,
        preset: &FilterEnvPreset,
    ) -> Result<Outcome> {
        let needs_wrapper = matches!(preset.resolution, 8 | 32);
        let ids = self.doc.fresh_ids(if needs_wrapper { 2 } else { 1 })?;
        let base_id = ids[0];
        let wrapper_id = if needs_wrapper { ids[1] } else { base_id };

        let stem = strip_groove_id_prefix(&preset.name).trim();
        let base_stem = if stem.is_empty() {
            "Filter Groove"
        } else {
            stem
        };
        let base_name = crate::unique_name_in(
            base_stem,
            self.doc.project().nodes.iter().filter_map(Node::name_str),
        );
        let wrapper_name = needs_wrapper.then(|| {
            let suffix = if preset.resolution == 32 {
                "1/32"
            } else {
                "1/8"
            };
            crate::unique_name_in(
                &format!("{base_name} {suffix}"),
                self.doc
                    .project()
                    .nodes
                    .iter()
                    .filter_map(Node::name_str)
                    .chain(std::iter::once(base_name.as_str())),
            )
        });
        let (nodes, bound_id) =
            preset.to_project_nodes(base_id, wrapper_id, base_name.clone(), wrapper_name);

        let mut edits: Vec<Edit> = nodes
            .into_iter()
            .map(|node| Edit::PutNode { node })
            .collect();
        edits.push(self.effect_edit(device_id, |d| {
            if let EffectKind::Filter(fp) = &mut d.kind {
                fp.env_node_id = Some(bound_id);
            }
            Ok(())
        })?);

        let label = format!("Forked '{}' → editable node '{base_name}'", preset.name);
        let out = self.commit(edits, label)?;
        self.workspace.select_node(Some(base_id));
        Ok(out)
    }

    /// Export the bound groove without changing the Filter or switching banks.
    pub(crate) fn begin_save_active_filter_groove(&mut self) -> Result<Outcome> {
        let Some(device_id) = self.active_filter_device() else {
            self.feedback.show(FILTER_REQUIRED.into());
            return Ok(Outcome::default());
        };
        self.begin_save_filter_groove(device_id)
    }

    fn groove_export_context(&self) -> GrooveContext<'_> {
        GrooveContext {
            document: self.durable_document(),
            project_file: self.doc.current_save_path(),
            assets: self.assets(),
            io: self.io.as_ref(),
        }
    }

    pub(crate) fn begin_save_filter_groove(&mut self, device_id: Id) -> Result<Outcome> {
        let prompt = self.groove_export_context().prepare(device_id)?;
        self.begin_save_filter_groove_input(prompt.save, prompt.current, prompt.initial)
    }

    pub(crate) fn request_groove_export(&mut self, plan: GrooveExport) -> Result<Outcome> {
        self.submit_groove(GrooveRequest::Submit(Arc::new(plan)))
    }

    pub(crate) fn replace_groove_bank(
        &mut self,
        approved: ApprovedGrooveExport,
    ) -> Result<Outcome> {
        let outcome = self.submit_groove(GrooveRequest::Replace(approved))?;
        self.overlays.take_value_input();
        Ok(outcome)
    }

    fn submit_groove(&mut self, request: GrooveRequest) -> Result<Outcome> {
        let input = self
            .overlays
            .value_input()
            .context("Reopen Save Filter Groove.")?;
        match self.groove_export_context().submit(input, request)? {
            GrooveResult::Confirm(plan) => {
                self.open_confirm_overlay(ConfirmAction::ReplaceGrooveBank(plan))
            }
            GrooveResult::Published(status) => self.feedback.show(status),
        }
        Ok(Outcome::default())
    }

    /// Resolve a file before publishing any change to the live bank.
    pub(crate) fn load_filter_groove_bank_from_path(&mut self, path: &Path) -> Result<Outcome> {
        let resolved =
            self.assets
                .resolve_groove_bank_path(self.io.as_ref(), self.doc.asset_base(), path);
        let catalog = self.io.load_filter_grooves_file(&resolved)?;
        self.activate_groove_bank(catalog, "Loaded")
    }

    /// Explicit reload restores the configured priority order. If a higher
    /// priority file is corrupt, leave the musician's active bank in place.
    pub(crate) fn reload_filter_groove_bank(&mut self) -> Result<Outcome> {
        let catalog = self
            .io
            .load_filter_grooves(&self.filter_groove_search_roots());
        self.activate_groove_bank(catalog, "Reloaded")
    }

    fn activate_groove_bank(
        &mut self,
        catalog: cadence_core::filter_patterns::FilterGrooveCatalog,
        verb: &str,
    ) -> Result<Outcome> {
        if let Some(error) = catalog.warnings().first() {
            bail!("Filter groove bank unchanged: {error}");
        }
        let count = catalog.len();
        let status = if count == 0 && catalog.source_path().is_none() {
            format!("{verb} Filter Groove Bank (no bank found in preset roots)")
        } else {
            let label = catalog
                .source_path()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .unwrap_or(cadence_core::filter_patterns::DEFAULT_GROOVE_BANK_FILE);
            format!(
                "{verb} Filter Groove Bank '{label}' ({count} groove{})",
                if count == 1 { "" } else { "s" }
            )
        };
        let mut outcome = self.cancel_active_preview_browser()?;
        // The mixer reads this table directly. Replacing the bank leaves the
        // prepared transport window and its event timing intact.
        self.set_filter_grooves(catalog);
        self.feedback.show(status);
        outcome.changed = true;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests;
