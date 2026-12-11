//! Bounded asynchronous sample browsing. Selection/decoding is session state;
//! only explicit acceptance writes an instrument patch or a pending workflow.
use super::*;
use std::sync::atomic::Ordering;
use std::sync::{
    atomic::AtomicU64,
    mpsc::{self, Receiver, SyncSender},
};
use std::thread;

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
#[derive(Clone, Debug)]
struct BrowserJob {
    token: u64,
    path: PathBuf,
    label: String,
}
struct BrowserResult {
    job: BrowserJob,
    result: Result<Arc<SampleData>, String>,
}
pub(super) struct BrowserLoader {
    tx: SyncSender<BrowserJob>,
    rx: Receiver<BrowserResult>,
    active: Arc<AtomicU64>,
}
impl BrowserLoader {
    fn new(io: Arc<dyn HostIo>) -> Result<Self> {
        Self::with_decoder(move |job| {
            io.load_sample_file(&job.path, Some(job.label.clone()))
                .map_err(|error| format!("{error:#}"))
        })
    }
    fn with_decoder(
        decode: impl Fn(&BrowserJob) -> Result<Arc<SampleData>, String> + Send + 'static,
    ) -> Result<Self> {
        let (tx, jobs) = mpsc::sync_channel::<BrowserJob>(1);
        let (results, rx) = mpsc::sync_channel(1);
        let active = Arc::new(AtomicU64::new(0));
        let worker_active = Arc::clone(&active);
        thread::Builder::new()
            .name("cadence-sample-browser".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    if worker_active.load(Ordering::Acquire) != job.token {
                        continue;
                    }
                    // A codec panic must not leave a pending acceptance waiting
                    // forever or prevent later files from being browsed.
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode(&job)))
                            .unwrap_or_else(|_| {
                                Err(
                            "Sample decoder failed unexpectedly; choose another file or reload"
                                .into(),
                        )
                            });
                    if worker_active.load(Ordering::Acquire) != job.token {
                        continue;
                    }
                    if results.send(BrowserResult { job, result }).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { tx, rx, active })
    }
}
pub(super) struct BrowserState {
    target: BrowserTarget,
    origin: Navigation,
    pub(super) searching: bool,
    pub(crate) scroll_offset: Option<usize>,
    selected_path: Option<PathBuf>,
    sample: Option<Arc<SampleData>>,
    error: Option<String>,
    loading: bool,
    job: Option<BrowserJob>,
    submitted: bool,
    pub(crate) audition_when_ready: bool,
    accept_when_ready: bool,
}
impl App {
    pub fn is_sample_browser(&self) -> bool {
        self.overlays.browser().is_some()
    }
    pub fn browser_busy(&self) -> bool {
        self.overlays.browser().is_some_and(|b| b.loading)
    }
    pub fn browser_accept_pending(&self) -> bool {
        self.overlays.browser().is_some_and(|b| b.accept_when_ready)
    }
    pub fn browser_view(&self) -> Option<BrowserView> {
        let state = self.overlays.browser()?;
        let selected = self.assets.library.cursor;
        let anchor = state.scroll_offset.unwrap_or(selected);
        let first = anchor.saturating_sub(30);
        let local_scroll = state.scroll_offset.map(|off| off.saturating_sub(first));
        let entries = self
            .assets
            .library
            .visible_entries()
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
                        let z = r.voice.as_ref().and_then(|v| v.zone(zone_id));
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
                self.overlays
                    .browser_return_workflow()
                    .map_or("rack draft".into(), |d| d
                        .sample_target_label(self.doc.project()))
            ),
            BrowserTarget::NewSampler => "Choose to create a Sampler Rack".into(),
        };
        let sample_meta_line = state.sample.as_ref().map(|sample| {
            format!(
                "{:.2}s  ·  {} Hz  ·  {}ch  ·  root {}",
                sample.duration_seconds(),
                sample.sample_rate,
                sample.channels,
                cadence_core::music::note_name(sample.meta.root_midi)
            )
        });
        Some(BrowserView {
            title: "SAMPLE BROWSER".into(),
            destination,
            query: self.assets.library.query.clone(),
            searching: state.searching,
            total: self.assets.library.total_count(),
            filtered: self.assets.library.filtered_count(),
            first,
            selected,
            scroll_offset: local_scroll,
            entries,
            loading: state.loading,
            error: state.error.clone(),
            sample: state.sample.clone(),
            sample_meta_line,
            status: if state.accept_when_ready {
                "Preparing the chosen sample before acceptance…".into()
            } else if state.audition_when_ready {
                "Preparing audition…".into()
            } else if state.loading {
                "Loading waveform and metadata…".into()
            } else if state.searching {
                "Type to filter · Enter apply filter · Esc clear search".into()
            } else if !self.assets.library.query.is_empty() {
                "A audition · Enter choose · Esc clear filter".into()
            } else {
                "A audition · Enter choose · Esc back".into()
            },
        })
    }
    pub(super) fn browse_samples(&mut self) -> Result<Outcome> {
        let target = if let Some((rack, zone_id, module_id)) = self.focused_sample_target() {
            BrowserTarget::AssignModule {
                rack,
                zone_id,
                module_id: Some(module_id),
            }
        } else if let Some(rack_id) = self.active_voice_rack_id() {
            if let Some(voice) = self.voice_patch(rack_id) {
                let z_idx = self.active_zone_index(voice);
                if let Some(zone) = voice.zones.get(z_idx) {
                    // Prefer the currently focused Sampler module (Panel pill or Patchbay focus),
                    // else the first Sampler module in the active zone, else None (auto-adds Sampler).
                    let focused_mod = match self.rack_ui().tab {
                        RackTab::Panel => self.active_panel_pill(rack_id).and_then(|(_, m)| m),
                        RackTab::Patchbay => self.focused_patchbay_module_in(zone),
                        RackTab::Zones => None,
                    };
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
        if self.assets.browser_loader.is_none() {
            self.assets.browser_loader = Some(BrowserLoader::new(Arc::clone(&self.io))?);
        }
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
                .overlays
                .workflow()
                .and_then(|d| d.selected_sample())
                .and_then(|(p, _)| self.resolve_library_sample_path(p)),
            BrowserTarget::AddZone { .. } | BrowserTarget::NewSampler => None,
        };
        if let Some(path) = preferred {
            let canonical_pref = self.io.canonicalize(&path).unwrap_or(path);
            let position = self
                .assets
                .library
                .visible_entries()
                .find(|(_, e)| {
                    e.path == canonical_pref
                        || self
                            .io
                            .canonicalize(&e.path)
                            .is_ok_and(|c| c == canonical_pref)
                })
                .map(|(i, _)| i);
            if let Some(position) = position {
                self.assets.library.cursor = position;
            }
        }
        let origin = self.navigation();
        self.overlays.open_browser(Box::new(BrowserState {
            target,
            origin,
            searching: false,
            scroll_offset: None,
            selected_path: None,
            sample: None,
            error: None,
            loading: false,
            job: None,
            submitted: false,
            audition_when_ready: false,
            accept_when_ready: false,
        }));
        self.input.count = None;
        self.refresh_browser_selection(false)?;
        let mut out = self.release_held();
        out.merge(self.stop_preview_audition_silent());
        Ok(out)
    }
    pub(crate) fn refresh_browser_selection(&mut self, force: bool) -> Result<()> {
        if force {
            self.assets.library.invalidate_decoded_cache();
        }
        let selected = self.assets.library.selected_entry().map(|e| {
            (
                self.io
                    .canonicalize(&e.path)
                    .unwrap_or_else(|_| e.path.clone()),
                e.label.clone(),
            )
        });
        let state = self.overlays.browser_mut().context("Browser missing")?;
        if !force && selected.as_ref().map(|(p, _)| p) == state.selected_path.as_ref() {
            return Ok(());
        }
        self.assets.browser_generation = self
            .assets
            .browser_generation
            .checked_add(1)
            .context("Browser request identity exhausted")?;
        if let Some(loader) = &self.assets.browser_loader {
            loader
                .active
                .store(self.assets.browser_generation, Ordering::Release);
        }
        state.sample = None;
        state.error = None;
        state.loading = false;
        state.job = None;
        state.submitted = false;
        state.audition_when_ready = false;
        state.accept_when_ready = false;
        state.selected_path = selected.as_ref().map(|(p, _)| p.clone());
        if let Some((path, label)) = selected {
            if !force {
                if let Some(sample) = self.assets.library.cached_path(&path) {
                    state.sample = Some(sample);
                    return Ok(());
                }
            }
            state.loading = true;
            state.job = Some(BrowserJob {
                token: self.assets.browser_generation,
                path,
                label,
            });
            self.submit_browser_job();
        }
        Ok(())
    }
    fn submit_browser_job(&mut self) {
        let Some(state) = self.overlays.browser() else {
            return;
        };
        if !state.loading || state.submitted {
            return;
        }
        let Some(job) = state.job.clone() else {
            return;
        };
        let loader = match self.assets.browser_loader.as_ref() {
            Some(loader) => loader,
            None => match BrowserLoader::new(Arc::clone(&self.io)) {
                Ok(loader) => self.assets.browser_loader.insert(loader),
                Err(error) => {
                    self.fail_browser_loader(format!("Could not start sample decoder: {error:#}"));
                    return;
                }
            },
        };
        loader.active.store(job.token, Ordering::Release);
        match loader.tx.try_send(job) {
            Ok(()) => {
                if let Some(state) = self.overlays.browser_mut() {
                    state.submitted = true;
                }
            }
            Err(mpsc::TrySendError::Full(_)) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.fail_browser_loader(
                    "Sample decoder disconnected; reload or choose another file to retry".into(),
                );
            }
        }
    }
    fn fail_browser_loader(&mut self, error: String) {
        if let Some(loader) = self.assets.browser_loader.take() {
            loader.active.store(0, Ordering::Release);
        }
        if let Some(state) = self.overlays.browser_mut() {
            if state.loading {
                state.loading = false;
                state.job = None;
                state.submitted = false;
                state.accept_when_ready = false;
                state.audition_when_ready = false;
                state.error = Some(error);
            }
        }
    }
    /// Called by live/headless hosts between input and rendering. Never waits on IO.
    pub fn poll_browser_updates(&mut self) -> Result<Outcome> {
        let mut ready = None;
        let mut disconnected = false;
        if let Some(loader) = &self.assets.browser_loader {
            loop {
                let result = match loader.rx.try_recv() {
                    Ok(result) => result,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                };
                if self
                    .overlays
                    .browser()
                    .and_then(|b| b.job.as_ref())
                    .is_some_and(|j| j.token == result.job.token && j.path == result.job.path)
                {
                    ready = Some(result);
                }
            }
        }
        if disconnected {
            if ready.is_some() {
                // A completed result remains valid even if its worker ended.
                // Future requests will create a fresh worker lazily.
                self.assets.browser_loader = None;
            } else {
                self.fail_browser_loader(
                    "Sample decoder disconnected; reload or choose another file to retry".into(),
                );
            }
        }
        let mut out = Outcome::default();
        if let (Some(result), Some(state)) = (ready, self.overlays.browser_mut()) {
            state.loading = false;
            state.job = None;
            state.submitted = false;
            let accept = state.accept_when_ready;
            let audition = state.audition_when_ready;
            state.accept_when_ready = false;
            state.audition_when_ready = false;
            match result.result {
                Ok(sample) => {
                    self.assets
                        .library
                        .cache_prepared(&result.job.path, Arc::clone(&sample));
                    state.sample = Some(Arc::clone(&sample));
                    state.error = None;
                    if accept {
                        return self.accept_browser_selection();
                    }
                    if audition {
                        let target = preview::PreviewAuditionTarget::BrowserSample {
                            path: result.job.path.clone(),
                        };
                        let aud = self.start_sample_preview(
                            target,
                            cadence_core::sampler::SamplePreview::full(sample),
                            result.job.label.clone(),
                        )?;
                        out.merge(aud);
                    }
                }
                Err(error) => state.error = Some(error),
            }
        }
        self.submit_browser_job();
        Ok(out)
    }
    pub(crate) fn browser_move(&mut self, delta: isize) -> Result<Outcome> {
        if let Some(b) = self.overlays.browser_mut() {
            b.scroll_offset = None;
        }
        self.assets.library.move_cursor(delta);
        self.refresh_browser_selection(false)?;
        Ok(self.stop_preview_audition_silent())
    }
    fn browser_query(&mut self, query: String) -> Result<Outcome> {
        if let Some(b) = self.overlays.browser_mut() {
            b.scroll_offset = None;
        }
        let selected = self.assets.library.selected_entry().map(|e| e.path.clone());
        self.assets.library.set_query(query);
        let matching = selected.and_then(|path| {
            self.assets
                .library
                .visible_entries()
                .find(|(_, e)| e.path == path)
                .map(|(i, _)| i)
        });
        self.assets.library.cursor = matching.unwrap_or(0);
        self.refresh_browser_selection(false)?;
        Ok(self.stop_preview_audition_silent())
    }
    pub(crate) fn close_browser(&mut self) -> Outcome {
        if let Some(loader) = &self.assets.browser_loader {
            loader.active.store(0, Ordering::Release);
        }
        if let Some(taken) = self.overlays.take_browser() {
            if !matches!(taken.target, BrowserTarget::Workflow)
                || self.overlays.workflow().is_none()
            {
                self.restore_navigation(taken.origin);
            }
        }
        self.status = "Sample browsing cancelled · rack unchanged".into();
        self.stop_preview_audition_silent()
    }
    pub(crate) fn accept_browser_selection(&mut self) -> Result<Outcome> {
        let Some(state) = self.overlays.browser_mut() else {
            return Ok(Outcome::default());
        };
        if state.loading {
            state.accept_when_ready = true;
            return Ok(Outcome::default());
        }
        let Some(sample) = state.sample.clone() else {
            state.error = Some("Choose a decodable sample first".into());
            return Ok(Outcome::default());
        };
        let Some(entry) = self.assets.library.selected_entry().cloned() else {
            return Ok(Outcome::default());
        };
        let exact = match self.io.canonicalize(&entry.path) {
            Ok(path) if self.io.is_file(&path) => path,
            _ => {
                state.error = Some(
                    "The chosen sample is no longer available; reload or choose another file"
                        .into(),
                );
                return Ok(Outcome::default());
            }
        };
        if state.selected_path.as_ref() != Some(&exact) {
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
                    .voice
                    .clone()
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
                        .overlays
                        .take_browser()
                        .context("Browser state missing")?;
                    self.restore_navigation(taken.origin);
                    if let Some(loader) = &self.assets.browser_loader {
                        loader.active.store(0, Ordering::Release);
                    }
                    out.merge(self.stop_preview_audition_silent());
                    self.status = format!("Loaded {} into {assigned_label}", entry.name);
                    return Ok(out);
                }
                Err(error) => {
                    if let Some(b) = self.overlays.browser_mut() {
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
                    .voice
                    .as_ref()
                    .context("The destination rack has no voice stage")?;
                ensure!(
                    voice.zones.len() < cadence_core::rack::MAX_ZONES,
                    "Rack already has the maximum {} zones",
                    cadence_core::rack::MAX_ZONES
                );
                let rack_name = rack_obj.name.clone();
                let next_id = voice.next_zone_id();
                let free_midi = crate::zones::next_free_midi(voice);
                let zname = crate::unique_name(
                    &entry.name,
                    voice.zones.iter().map(|z| z.name.as_str()),
                    Some(32),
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
                        .overlays
                        .take_browser()
                        .context("Browser state missing")?;
                    self.restore_navigation(taken.origin);
                    {
                        let ui = self.rack_ui_mut();
                        ui.zone_cursor = created_idx;
                        ui.panel_slot = 0;
                        ui.patchbay_cable_id = None;
                    }
                    if let Some(v) = self.voice_patch(id).cloned() {
                        self.clamp_rack_state(&v);
                    }
                    let count = self.control_descriptors().len();
                    self.workspace.set_control_cursor(
                        self.workspace.control_cursor().min(count.saturating_sub(1)),
                    );
                    if let Some(loader) = &self.assets.browser_loader {
                        loader.active.store(0, Ordering::Release);
                    }
                    out.merge(self.stop_preview_audition_silent());
                    self.status = format!("Added zone {} ({created_label})", entry.name);
                    return Ok(out);
                }
                Err(error) => {
                    if let Some(b) = self.overlays.browser_mut() {
                        b.error = Some(format!("{error:#}"));
                    }
                    return Ok(Outcome::default());
                }
            }
        }
        let taken = self
            .overlays
            .take_browser()
            .context("Browser state missing")?;
        if let Some(loader) = &self.assets.browser_loader {
            loader.active.store(0, Ordering::Release);
        }
        let mut out = if matches!(target, BrowserTarget::Workflow) {
            let (mut draft, origin) = self
                .overlays
                .take_workflow()
                .context("Rack draft missing")?;
            let next = draft.set_sample(self.doc.project(), path, entry.name);
            self.open_workflow_draft(*draft, origin);
            self.apply_workflow_outcome(next)?
        } else {
            let draft = WorkflowDraft::rack_with_sample(
                self.doc.project(),
                self.workflow_context(),
                path,
                entry.name,
                &self.assets.presets,
            );
            self.open_workflow_draft(draft, Some(taken.origin));
            Outcome::default()
        };
        out.merge(self.stop_preview_audition_silent());
        Ok(out)
    }
    pub(super) fn handle_browser(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.code == KeyCode::Esc {
            if self.overlays.browser().is_some_and(|b| b.searching) {
                if let Some(b) = self.overlays.browser_mut() {
                    b.searching = false;
                }
                return self.browser_query(String::new());
            }
            if !self.assets.library.query.is_empty() {
                return self.browser_query(String::new());
            }
            return Ok(self.close_browser());
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return Ok(Outcome::default());
        }
        if key.kind == KeyEventKind::Repeat
            && matches!(
                key.code,
                KeyCode::Enter | KeyCode::Char('a' | 'A' | 'r' | 'R' | ' ')
            )
        {
            return Ok(Outcome::default());
        }
        let searching = self.overlays.browser().is_some_and(|b| b.searching);
        if searching {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code != KeyCode::Char('u') {
                return Ok(Outcome::default());
            }
            match key.code {
                KeyCode::Enter | KeyCode::Tab => {
                    if let Some(b) = self.overlays.browser_mut() {
                        b.searching = false;
                    }
                }
                KeyCode::Up => return self.browser_move(-1),
                KeyCode::Down => return self.browser_move(1),
                KeyCode::Backspace => {
                    let mut q = self.assets.library.query.clone();
                    q.pop();
                    return self.browser_query(q);
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return self.browser_query(String::new())
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && self.assets.library.query.len() < 256 =>
                {
                    let mut q = self.assets.library.query.clone();
                    q.push(c);
                    return self.browser_query(q);
                }
                _ => {}
            }
            return Ok(Outcome::default());
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Outcome::default());
        }
        match key.code {
            KeyCode::Char('/') => {
                if let Some(b) = self.overlays.browser_mut() {
                    b.searching = true;
                }
            }
            KeyCode::Down => return self.browser_move(1),
            KeyCode::Up => return self.browser_move(-1),
            KeyCode::PageDown => return self.browser_move(16),
            KeyCode::PageUp => return self.browser_move(-16),
            KeyCode::Home => {} // handled globally before browser dispatch
            KeyCode::Char('G') | KeyCode::End => {
                self.assets.library.cursor = self.assets.library.filtered_count().saturating_sub(1);
                self.refresh_browser_selection(false)?;
                return Ok(self.stop_preview_audition_silent());
            }
            KeyCode::Char('0') => {
                self.assets.library.cursor = 0;
                self.refresh_browser_selection(false)?;
                return Ok(self.stop_preview_audition_silent());
            }
            KeyCode::Char(' ') => {
                return self.toggle_play_or_stop_preview();
            }
            KeyCode::Enter => return self.accept_browser_selection(),
            KeyCode::Char('a' | 'A') => {
                let sample_and_info = {
                    let Some(state) = self.overlays.browser_mut() else {
                        return Ok(Outcome::default());
                    };
                    if let Some(sample) = &state.sample {
                        let path = state
                            .selected_path
                            .clone()
                            .unwrap_or_else(|| sample.resolved_path.clone());
                        let label = self
                            .assets
                            .library
                            .selected_entry()
                            .map_or_else(|| sample.name.clone(), |e| e.name.clone());
                        Some((Arc::clone(sample), path, label))
                    } else if state.loading {
                        state.audition_when_ready = true;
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
            }
            KeyCode::Char('r') => self.refresh_browser_selection(true)?,
            KeyCode::Char('R') => {
                let selected = self
                    .assets
                    .library
                    .selected_entry()
                    .map(|entry| entry.path.clone());
                let io = Arc::clone(&self.io);
                self.assets.library.rescan_with(
                    |p| io.canonicalize(p).unwrap_or_else(|_| p.to_path_buf()),
                    |dir| {
                        Ok(io
                            .read_dir(dir)?
                            .into_iter()
                            .map(|e| (e.path, e.is_dir))
                            .collect())
                    },
                );
                let position = selected.and_then(|path| {
                    self.assets
                        .library
                        .visible_entries()
                        .find(|(_, entry)| entry.path == path)
                        .map(|(index, _)| index)
                });
                self.assets.library.cursor = position.unwrap_or(0);
                self.refresh_browser_selection(true)?;
            }
            _ => {}
        }
        Ok(Outcome::default())
    }
    pub(super) fn clear_browser(&mut self) {
        if let Some(loader) = &self.assets.browser_loader {
            loader.active.store(0, Ordering::Release);
        }
        self.overlays.take_browser();
    }
    pub(super) fn stop_pending_browser_audition(&mut self) {
        if let Some(state) = self.overlays.browser_mut() {
            state.audition_when_ready = false;
        }
    }
}

#[cfg(test)]
mod tests;
