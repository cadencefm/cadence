//! Bounded asynchronous sample browsing. Selection/decoding is session state;
//! only explicit acceptance writes an instrument patch or a pending workflow.
use super::*;
use crate::preview_browser::{FilterCommand, FilterInput, FilterListKeyOutcome, PreviewSession};
use crate::state::{SampleIntent, SampleRequest};

/// The actions offered by a browser, shared by pointer and keyboard input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowserAction {
    Load,
    Audition,
    Save,
    Fork,
}

impl BrowserAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Load => "Load",
            Self::Audition => "Audition",
            Self::Save => "Save",
            Self::Fork => "Fork",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum BrowserTarget {
    Workflow,
    AssignModule {
        rack: Id,
        zone_id: u16,
        module_id: Option<u16>,
    },
    AddZone {
        rack: Id,
    },
    NewSampler,
}
#[derive(Clone, Debug)]
pub struct BrowserEntryView {
    pub index: usize,
    pub label: String,
    pub category: String,
    pub path: String,
    pub selected: bool,
}
#[derive(Clone, Debug)]
pub struct BrowserView {
    pub actions: Vec<BrowserAction>,
    pub title: String,
    pub destination: String,
    pub query: String,
    pub searching: bool,
    pub total: usize,
    pub filtered: usize,
    pub first: usize,
    pub selected: usize,
    pub scroll_offset: Option<usize>,
    pub entries: Vec<BrowserEntryView>,
    pub loading: bool,
    pub error: Option<String>,
    pub sample: Option<Arc<SampleData>>,
    pub sample_meta_line: Option<String>,
    pub status: String,
}
pub(super) struct BrowserState {
    target: BrowserTarget,
    session: PreviewSession<Navigation>,
    pub(crate) input: FilterInput,
    pub(crate) scroll_offset: Option<usize>,
    error: Option<String>,
}
impl BrowserState {
    pub(crate) fn selection_changed(&mut self) {
        self.error = None;
        self.scroll_offset = None;
    }
}
impl App {
    pub(crate) fn activate_browser_action(&mut self, action: BrowserAction) -> Result<Outcome> {
        match (self.overlays().top(), action) {
            (Some(ActiveOverlay::Browser(_)), BrowserAction::Load) => {
                self.accept_browser_selection()
            }
            (Some(ActiveOverlay::Browser(_)), BrowserAction::Audition) => {
                self.audition_browser_selection()
            }
            (Some(ActiveOverlay::PresetBrowser(_)), BrowserAction::Load) => {
                self.commit_preset_browser()
            }
            (Some(ActiveOverlay::PresetBrowser(browser)), BrowserAction::Audition) => {
                self.audition_rack_preview(browser.rack_id)
            }
            (Some(ActiveOverlay::PresetBrowser(browser)), BrowserAction::Save) => {
                let rack = browser.rack_id;
                let mut out = self.cancel_active_preview_browser()?;
                out.merge(self.begin_workflow(WorkflowKind::SavePreset(rack))?);
                Ok(out)
            }
            (Some(ActiveOverlay::GrooveBrowser(_)), BrowserAction::Load) => {
                self.commit_groove_browser()
            }
            (Some(ActiveOverlay::GrooveBrowser(_)), BrowserAction::Fork) => {
                self.fork_from_groove_browser()
            }
            (Some(ActiveOverlay::GrooveBrowser(browser)), BrowserAction::Save) => {
                let device = browser.device_id;
                let mut out = self.cancel_active_preview_browser()?;
                out.merge(self.begin_save_filter_groove(device)?);
                Ok(out)
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn audition_browser_selection(&mut self) -> Result<Outcome> {
        let sample_and_info = {
            let owners = self.owners();
            let Some(state) = owners.overlays.browser_mut() else {
                return Ok(Outcome::default());
            };
            if let Some(sample) = owners.assets.prepared_sample() {
                let path = owners
                    .assets
                    .sample_preview_path()
                    .unwrap_or(&sample.resolved_path)
                    .to_owned();
                let label = owners
                    .assets
                    .selected_sample_entry()
                    .map_or_else(|| sample.name.clone(), |e| e.name.clone());
                Some((Arc::clone(sample), path, label))
            } else if owners.assets.defer_sample_action(SampleIntent::Audition) {
                None
            } else {
                state.error = Some("Choose a decodable sample to audition".into());
                None
            }
        };
        if let Some((sample, path, label)) = sample_and_info {
            return self.toggle_sample_preview(
                preview::PreviewAuditionTarget::BrowserSample { path },
                cadence_core::sampler::SamplePreview::full(sample),
                label,
            );
        }
        Ok(Outcome::default())
    }

    pub fn is_sample_browser(&self) -> bool {
        self.overlays().browser().is_some()
    }
    pub fn browser_busy(&self) -> bool {
        self.assets().pending_preset().is_some()
            || (self.is_sample_browser() && self.assets().sample_loading())
    }
    pub fn browser_accept_pending(&self) -> bool {
        self.is_sample_browser()
            && self.assets().pending_sample_action() == Some(SampleIntent::Accept)
    }
    pub fn browser_view(&self) -> Option<BrowserView> {
        let state = self.overlays().browser()?;
        let selected = self.assets().sample_cursor();
        let anchor = state.scroll_offset.unwrap_or(selected);
        let first = anchor.saturating_sub(30);
        let local_scroll = state.scroll_offset.map(|off| off.saturating_sub(first));
        let entries = self
            .assets()
            .visible_samples()
            .skip(first)
            .take(61)
            .map(|(index, e)| BrowserEntryView {
                index,
                label: e.label.clone(),
                category: e.category.clone(),
                path: e.path.to_string_lossy().into_owned(),
                selected: index == selected,
            })
            .collect();
        let destination = match state.target {
            BrowserTarget::AssignModule {
                rack,
                zone_id,
                module_id,
            } => {
                let (rack_name, zone_name, mod_label) = self
                    .rack(rack)
                    .map(|r| {
                        let z = r.voice_patch().and_then(|v| v.zone(zone_id));
                        let zn = z.map_or("zone", |z| z.name.as_str());
                        let ml = module_id
                            .and_then(|mid| z.and_then(|z| z.module(mid)).map(|m| m.name.as_str()))
                            .unwrap_or("Sampler");
                        (r.name.as_str(), zn, ml)
                    })
                    .unwrap_or(("missing", "zone", "Sampler"));
                format!("Assign to {rack_name} · {zone_name} · {mod_label}")
            }
            BrowserTarget::AddZone { rack } => {
                let rack_name = self.rack(rack).map_or("missing", |r| r.name.as_str());
                format!("Add new zone to {rack_name}")
            }
            BrowserTarget::Workflow => format!(
                "Choose for {}",
                self.overlays()
                    .browser_return_workflow()
                    .map_or("rack draft".into(), |d| d
                        .sample_target_label(self.doc().project()))
            ),
            BrowserTarget::NewSampler => "Choose to create a Sampler Rack".into(),
        };
        let sample_meta_line = self.assets().prepared_sample().map(|sample| {
            format!(
                "{:.2}s  ·  {} Hz  ·  {}ch  ·  root {}",
                sample.duration_seconds(),
                sample.sample_rate,
                sample.channels,
                cadence_core::music::note_name(sample.meta.root_midi)
            )
        });
        Some(BrowserView {
            actions: vec![BrowserAction::Audition, BrowserAction::Load],
            title: "SAMPLE BROWSER".into(),
            destination,
            query: self.assets().sample_query().to_owned(),
            searching: state.input.searching(),
            total: self.assets().sample_count(),
            filtered: self.assets().filtered_sample_count(),
            first,
            selected,
            scroll_offset: local_scroll,
            entries,
            loading: self.assets().sample_loading(),
            error: state
                .error
                .clone()
                .or_else(|| self.assets().sample_decode_error().map(str::to_owned)),
            sample: self.assets().prepared_sample().cloned(),
            sample_meta_line,
            status: if self.browser_accept_pending() {
                "Preparing the chosen sample before acceptance…".into()
            } else if self.assets().pending_sample_action() == Some(SampleIntent::Audition) {
                "Preparing audition…".into()
            } else if self.assets().sample_loading() {
                "Loading waveform and metadata…".into()
            } else if state.input.searching() {
                "Filtering samples".into()
            } else if !self.assets().sample_query().is_empty() {
                "Filtered samples".into()
            } else {
                "Ready".into()
            },
        })
    }
    pub(super) fn browse_samples(&mut self) -> Result<Outcome> {
        if let Some(target) = self.focused_sample_target() {
            return self.sample_deck_browse_assign(target);
        }
        let target = if let Some(rack_id) = self.active_voice_rack_id() {
            if let Some(voice) = self.voice_patch(rack_id) {
                let z_idx = self.active_zone_index(rack_id, voice);
                if let Some(zone) = voice.zones.get(z_idx) {
                    // Prefer the currently focused Sampler module (Panel pill or Patchbay focus),
                    // else the first Sampler module in the active zone, else None (auto-adds Sampler).
                    let focused_mod = self.rack_ui_for(rack_id).focused_module(zone);
                    let module_id = focused_mod
                        .filter(|&mid| {
                            zone.module(mid)
                                .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                        })
                        .or_else(|| {
                            zone.modules
                                .iter()
                                .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                                .map(|m| m.id)
                        });
                    BrowserTarget::AssignModule {
                        rack: rack_id,
                        zone_id: zone.id,
                        module_id,
                    }
                } else {
                    BrowserTarget::NewSampler
                }
            } else {
                BrowserTarget::NewSampler
            }
        } else {
            BrowserTarget::NewSampler
        };
        self.begin_sample_browser(target)
    }
    pub(super) fn begin_sample_browser(&mut self, target: BrowserTarget) -> Result<Outcome> {
        let mut out = self.cancel_active_preview_browser()?;
        let preferred = match target {
            BrowserTarget::AssignModule {
                rack,
                zone_id,
                module_id,
            } => self
                .voice_patch(rack)
                .and_then(|v| v.zone(zone_id))
                .and_then(|z| {
                    let m = module_id.and_then(|mid| z.module(mid)).or_else(|| {
                        z.modules
                            .iter()
                            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    })?;
                    match &m.kind {
                        ModuleKind::Sampler(smp) => smp.path.as_deref(),
                        _ => None,
                    }
                })
                .and_then(|p| self.resolve_library_sample_path(p)),
            BrowserTarget::Workflow => self
                .overlays()
                .workflow()
                .and_then(|d| d.selected_sample())
                .and_then(|(p, _)| self.resolve_library_sample_path(p)),
            BrowserTarget::AddZone { .. } | BrowserTarget::NewSampler => None,
        };
        let owners = self.owners();
        owners
            .assets
            .request_sample(owners.io, SampleRequest::Open(preferred))?;
        let session = PreviewSession::capture(self.doc(), self.navigation());
        self.set_status("Sample Browser");
        self.overlays_mut().open_browser(Box::new(BrowserState {
            target,
            session,
            input: FilterInput::default(),
            scroll_offset: None,
            error: None,
        }));
        out.merge(self.release_held());
        out.merge(self.stop_preview_audition_silent());
        Ok(out)
    }
    fn change_sample_selection(&mut self, request: SampleRequest) -> Result<bool> {
        self.overlays().browser().context("Browser missing")?;
        let owners = self.owners();
        if !owners.assets.request_sample(owners.io, request)? {
            return Ok(false);
        }
        self.overlays_mut().sample_selection_changed();
        Ok(true)
    }

    pub(crate) fn select_browser_row(&mut self, row: usize, activate: bool) -> Result<Outcome> {
        if !self.change_sample_selection(SampleRequest::Select(row))? {
            return Ok(Outcome::default());
        }
        if activate {
            self.accept_browser_selection()
        } else {
            Ok(self.stop_preview_audition_silent())
        }
    }

    /// Drain only completions belonging to the same document and browser.
    pub fn poll_browser_updates(&mut self) -> Result<Outcome> {
        if self.assets().pending_preset().is_some() {
            return self.poll_rack_preview();
        }
        let Some(browser) = self.overlays().browser() else {
            self.assets_mut().cancel_sample_selection();
            return Ok(Outcome::default());
        };
        if !browser.session.is_current(self.doc()) {
            self.assets_mut().cancel_sample_selection();
            return Ok(Outcome::default());
        }
        let owners = self.owners();
        match owners.assets.poll_sample(owners.io) {
            Some(SampleIntent::Accept) => self.accept_browser_selection(),
            Some(SampleIntent::Audition) => self.audition_browser_selection(),
            None => Ok(Outcome::default()),
        }
    }

    pub(crate) fn close_browser(&mut self) -> Outcome {
        self.assets_mut().cancel_sample_selection();
        if let Some(taken) = self.overlays_mut().take_browser() {
            if taken.session.is_current(self.doc())
                && (!matches!(taken.target, BrowserTarget::Workflow)
                    || self.overlays().workflow().is_none())
            {
                self.restore_navigation(taken.session.original);
            }
        }
        self.set_status("Sample browsing cancelled · rack unchanged");
        self.stop_preview_audition_silent()
    }
    pub(crate) fn accept_browser_selection(&mut self) -> Result<Outcome> {
        if self
            .overlays()
            .browser()
            .is_some_and(|state| !state.session.is_current(self.doc()))
        {
            let out = self.close_browser();
            self.set_status("Project changed during sample selection. Reopen the browser to load.");
            return Ok(out);
        }
        let owners = self.owners();
        let Some(state) = owners.overlays.browser_mut() else {
            return Ok(Outcome::default());
        };
        if owners.assets.defer_sample_action(SampleIntent::Accept) {
            return Ok(Outcome::default());
        }
        let Some(sample) = owners.assets.prepared_sample().cloned() else {
            state.error = Some("Choose a decodable sample first".into());
            return Ok(Outcome::default());
        };
        let Some(entry) = owners.assets.selected_sample_entry().cloned() else {
            return Ok(Outcome::default());
        };
        let exact = match owners.io.canonicalize(&entry.path) {
            Ok(path) if owners.io.is_file(&path) => path,
            _ => {
                state.error = Some(
                    "The chosen sample is no longer available; reload or choose another file"
                        .into(),
                );
                return Ok(Outcome::default());
            }
        };
        if owners.assets.sample_preview_path() != Some(exact.as_path()) {
            state.error = Some("Sample selection changed; reload or choose again".into());
            return Ok(Outcome::default());
        }
        let target = state.target;
        let path = self
            .portable_sample_locator(&exact)
            .unwrap_or_else(|_| entry.label.clone());
        if let BrowserTarget::AssignModule {
            rack: id,
            zone_id,
            module_id,
        } = target
        {
            let mut assigned_label = String::new();
            let result = (|| {
                let rack_obj = self
                    .rack(id)
                    .context("The destination rack no longer exists")?;
                let rack_name = rack_obj.name.clone();
                let mut voice = rack_obj
                    .voice_patch()
                    .cloned()
                    .context("The destination rack has no voice stage")?;
                let zone = voice
                    .zone_mut(zone_id)
                    .context("The destination zone no longer exists")?;
                let sampler_id = Self::ensure_zone_sampler_module(zone, module_id)?;
                zone.apply_sample_defaults(Some(sampler_id), path.clone(), &sample);
                zone.validate()?;
                let mod_name = zone
                    .module(sampler_id)
                    .map_or("Sampler", |m| m.name.as_str());
                assigned_label = format!("{rack_name} · {} · {mod_name}", zone.name);
                self.commit_edit(Edit::UpdateRackVoice { id, voice })
            })();
            match result {
                Ok(mut out) => {
                    // Accepting reloaded bytes at the same path/metadata is a
                    // resource publication, even when the authored patch is equal.
                    if !out.changed {
                        self.sync_loaded_samples();
                        out.samples_changed = true;
                    }
                    let taken = self
                        .overlays_mut()
                        .take_browser()
                        .context("Browser state missing")?;
                    self.restore_navigation(taken.session.original);
                    self.assets_mut().cancel_sample_selection();
                    out.merge(self.stop_preview_audition_silent());
                    self.set_status(format!("Loaded {} into {assigned_label}", entry.name));
                    return Ok(out);
                }
                Err(error) => {
                    if let Some(b) = self.overlays_mut().browser_mut() {
                        b.error = Some(format!("{error:#}"));
                    }
                    return Ok(Outcome::default());
                }
            }
        }
        if let BrowserTarget::AddZone { rack: id } = target {
            let mut created_idx = 0usize;
            let mut created_label = String::new();
            let result = (|| {
                let rack_obj = self
                    .rack(id)
                    .context("The destination rack no longer exists")?;
                let voice = rack_obj
                    .voice_patch()
                    .context("The destination rack has no voice stage")?;
                ensure!(
                    voice.zones.len() < cadence_core::rack::MAX_ZONES,
                    "Rack already has the maximum {} zones",
                    cadence_core::rack::MAX_ZONES
                );
                let rack_name = rack_obj.name.clone();
                let next_id = self.doc().zone_ids(id)?.allocate()?;
                let free_midi = crate::zones::next_free_midi(voice);
                let zname = crate::unique_name(
                    &entry.name,
                    voice.zones.iter().map(|z| z.name.as_str()),
                    Some(RackZone::MAX_NAME_CHARS),
                );
                let is_pad_kit = voice.zones.iter().any(|z| z.low_midi == z.high_midi);
                let mut zone = if is_pad_kit {
                    RackZone::sample_pad(next_id, zname.clone(), free_midi, &path)
                } else {
                    RackZone::blank_sample(next_id, zname.clone())
                };
                let resolved_fallback = if is_pad_kit {
                    free_midi
                } else {
                    cadence_core::sampler::parse_filename_midi(&sample.name)
                        .or_else(|| cadence_core::sampler::parse_filename_midi(&path))
                        .unwrap_or(60)
                };
                zone.apply_sample_metadata(
                    Some(1),
                    path.clone(),
                    &sample.meta,
                    sample.frames,
                    resolved_fallback,
                );
                if is_pad_kit {
                    zone.low_midi = free_midi;
                    zone.high_midi = free_midi;
                    zone.root_midi = free_midi;
                    if let Some(ModuleKind::Sampler(s)) = zone.module_mut(1).map(|m| &mut m.kind) {
                        s.root_midi = free_midi;
                    }
                }
                zone.validate()?;
                created_idx = voice.zones.len();
                created_label = format!("{rack_name} · {zname}");
                self.commit(
                    vec![Edit::AddRackZone {
                        rack: id,
                        zone,
                        index: None,
                    }],
                    format!("Added sample zone '{zname}' → {rack_name}"),
                )
            })();
            match result {
                Ok(mut out) => {
                    let taken = self
                        .overlays_mut()
                        .take_browser()
                        .context("Browser state missing")?;
                    self.restore_navigation(taken.session.original);
                    self.select_zone_index(id, created_idx, None);
                    self.assets_mut().cancel_sample_selection();
                    out.merge(self.stop_preview_audition_silent());
                    self.set_status(format!("Added zone {} ({created_label})", entry.name));
                    return Ok(out);
                }
                Err(error) => {
                    if let Some(b) = self.overlays_mut().browser_mut() {
                        b.error = Some(format!("{error:#}"));
                    }
                    return Ok(Outcome::default());
                }
            }
        }
        let taken = self
            .overlays_mut()
            .take_browser()
            .context("Browser state missing")?;
        self.assets_mut().cancel_sample_selection();
        let mut out = if matches!(target, BrowserTarget::Workflow) {
            let owners = self.owners();
            let draft = owners
                .overlays
                .workflow_mut()
                .context("Rack draft missing")?;
            let next = draft.set_sample(owners.doc.project(), path, entry.name);
            owners.feedback.show(draft.kind().title().to_owned());
            self.apply_workflow_outcome(next)?
        } else {
            let draft = WorkflowDraft::rack_with_sample(
                self.doc().project(),
                self.workflow_context(),
                path,
                entry.name,
                self.presets(),
            );
            self.open_workflow_draft(draft, Some(taken.session.original));
            Outcome::default()
        };
        out.merge(self.stop_preview_audition_silent());
        Ok(out)
    }
    pub(super) fn handle_browser(&mut self, key: KeyEvent) -> Result<Outcome> {
        let owners = self.owners();
        let Some(browser) = owners.overlays.browser_mut() else {
            return Ok(Outcome::default());
        };
        browser.scroll_offset = None;
        match browser.input.command(
            key,
            owners.assets.sample_query(),
            owners.assets.sample_cursor(),
            || owners.assets.filtered_sample_count(),
            16,
            256,
        ) {
            FilterCommand::Query(query) => {
                self.change_sample_selection(SampleRequest::Query(query))?;
                return Ok(self.stop_preview_audition_silent());
            }
            FilterCommand::Select(row) => return self.select_browser_row(row, false),
            FilterCommand::Action(action) => match action {
                FilterListKeyOutcome::CancelBrowser => return Ok(self.close_browser()),
                FilterListKeyOutcome::CommitBrowser => {
                    return self.activate_browser_action(BrowserAction::Load)
                }
                FilterListKeyOutcome::ToggleTransport => return self.toggle_play_or_stop_preview(),
                FilterListKeyOutcome::Unhandled => {}
                _ => return Ok(Outcome::default()),
            },
        }
        use crate::commands::browser::SampleVerb;
        match SampleVerb::resolve(key) {
            Some(SampleVerb::Audition) => {
                return self.activate_browser_action(BrowserAction::Audition)
            }
            Some(SampleVerb::Reload) => {
                self.change_sample_selection(SampleRequest::Reload)?;
            }
            Some(SampleVerb::Rescan) => {
                self.change_sample_selection(SampleRequest::Rescan)?;
            }
            None => {}
        }
        Ok(Outcome::default())
    }
    pub(super) fn clear_browser(&mut self) {
        self.assets_mut().cancel_sample_selection();
        self.overlays_mut().take_browser();
    }
    pub(super) fn stop_pending_browser_audition(&mut self) {
        self.assets_mut().cancel_sample_audition();
    }
}
