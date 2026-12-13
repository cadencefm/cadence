//! Bounded asynchronous sample browsing. Selection/decoding is session state;
//! only explicit acceptance writes an instrument patch or a pending workflow.
use super::*;
use crate::controller::dispatch::playback::assets::{SampleIntent, SampleRequest};
use crate::preview_browser::{FilterCommand, FilterInput, FilterListKeyOutcome, PreviewSession};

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
pub(crate) enum BrowserTarget {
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
    pub hints: Vec<(String, String)>,
}
pub(crate) struct BrowserState {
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
/// Narrow outcome of dispatching a browser toolbar/load/audition/save/fork action.
pub(in crate::controller) enum BrowserActionOutcome {
    Done,
    Message(String),
    KeepTrial(String),
    InstallPreset(Id, Box<cadence_core::presets::RackPreset>),
    Select(SelectionEdit),
    SampleIntent(SampleIntent),
    Audition(AuditionRequest),
    SavePreset(Id),
    SaveGroove(Id),
}

/// Narrow outcome of a keystroke in the sample browser.
pub(in crate::controller) enum SampleBrowserKeyOutcome {
    Done,
    PlayOrStopPreview,
    Load,
    Dismiss,
    SampleIntent(SampleIntent),
    SelectSample {
        request: SampleRequest,
        accept: bool,
    },
}

impl crate::Editor {
    pub(in crate::controller) fn browser_action(
        &self,
        doc: &Document,
        action: BrowserAction,
    ) -> Result<BrowserActionOutcome> {
        use groove_browser::GrooveLoadOutcome;
        use preset_browser::PresetLoadOutcome;
        Ok(match (self.overlays().top(), action) {
            (Some(ActiveOverlay::Browser(_)), BrowserAction::Load) => {
                BrowserActionOutcome::SampleIntent(SampleIntent::Accept)
            }
            (Some(ActiveOverlay::Browser(_)), BrowserAction::Audition) => {
                BrowserActionOutcome::SampleIntent(SampleIntent::Audition)
            }
            (Some(ActiveOverlay::PresetBrowser(browser)), BrowserAction::Load) => {
                match browser.load(doc)? {
                    PresetLoadOutcome::Message(msg) => BrowserActionOutcome::Message(msg),
                    PresetLoadOutcome::KeepTrial(msg) => BrowserActionOutcome::KeepTrial(msg),
                    PresetLoadOutcome::InstallPreset(id, preset) => {
                        BrowserActionOutcome::InstallPreset(id, preset)
                    }
                }
            }
            (Some(ActiveOverlay::PresetBrowser(browser)), BrowserAction::Audition) => {
                BrowserActionOutcome::Audition(AuditionRequest::Rack(browser.rack_id))
            }
            (Some(ActiveOverlay::PresetBrowser(browser)), BrowserAction::Save) => {
                BrowserActionOutcome::SavePreset(browser.rack_id)
            }
            (
                Some(ActiveOverlay::GrooveBrowser(browser)),
                BrowserAction::Load | BrowserAction::Fork,
            ) => match browser.load(doc, matches!(action, BrowserAction::Fork))? {
                GrooveLoadOutcome::Message(msg) => BrowserActionOutcome::Message(msg),
                GrooveLoadOutcome::KeepTrial(msg) => BrowserActionOutcome::KeepTrial(msg),
                GrooveLoadOutcome::Select(edit) => BrowserActionOutcome::Select(edit),
            },
            (Some(ActiveOverlay::GrooveBrowser(browser)), BrowserAction::Save) => {
                BrowserActionOutcome::SaveGroove(browser.device_id)
            }
            _ => BrowserActionOutcome::Done,
        })
    }

    pub(in crate::controller) fn browser_target(&self, project: &Project) -> Result<BrowserTarget> {
        let w = self.workspace();
        if w.sample_deck_focused() {
            let (rack, zone_id, module) = w
                .sample_target_at(project, Some(w.layout().focus()))
                .context("Sampler module missing")?;
            return Ok(BrowserTarget::AssignModule {
                rack,
                zone_id,
                module_id: Some(module),
            });
        }
        let Some(rack) = w.active_voice_rack(project) else {
            return Ok(BrowserTarget::NewSampler);
        };
        let Some(zone) = w.active_rack_zone(project, rack) else {
            return Ok(BrowserTarget::NewSampler);
        };
        let module_id = w
            .rack_ui_for_rack(rack)
            .focused_module(zone)
            .filter(|id| {
                zone.module(*id)
                    .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            })
            .or_else(|| {
                zone.modules
                    .iter()
                    .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    .map(|m| m.id)
            });
        Ok(BrowserTarget::AssignModule {
            rack,
            zone_id: zone.id,
            module_id,
        })
    }
}

impl BrowserTarget {
    pub(in crate::controller) fn preferred<'a>(
        self,
        project: &'a Project,
        overlays: &'a OverlayStack,
    ) -> Result<Option<&'a str>> {
        Ok(match self {
            Self::AssignModule {
                rack,
                zone_id,
                module_id,
            } => {
                let zone = project
                    .voice_patch(rack)
                    .and_then(|v| v.zone(zone_id))
                    .context("Destination zone missing")?;
                match module_id {
                    Some(module) => {
                        let sampler = crate::param_ops::sampler_module(
                            project,
                            cadence_core::rack::module_sample_key(rack, zone_id, module),
                        )
                        .context("Destination sampler missing")?;
                        sampler.path.as_deref()
                    }
                    None => zone.modules.iter().find_map(|m| match &m.kind {
                        ModuleKind::Sampler(s) => s.path.as_deref(),
                        _ => None,
                    }),
                }
            }
            Self::Workflow => overlays
                .workflow()
                .context("Rack draft missing")?
                .selected_sample()
                .map(|(p, _)| p),
            Self::AddZone { rack } => {
                project
                    .voice_patch(rack)
                    .context("Destination rack missing")?;
                None
            }
            Self::NewSampler => None,
        })
    }
}

impl BrowserState {
    pub(super) fn open(doc: &Document, target: BrowserTarget, origin: Navigation) -> Self {
        Self {
            target,
            session: PreviewSession::capture(doc, origin),
            input: FilterInput::default(),
            scroll_offset: None,
            error: None,
        }
    }
    pub(in crate::controller) fn target(&self, doc: &Document) -> Result<BrowserTarget> {
        self.session.check(doc)?;
        Ok(self.target)
    }

    pub(super) fn origin(self, doc: &Document) -> Option<Navigation> {
        self.session
            .is_current(doc)
            .then_some(self.session.original)
    }
    pub(super) fn original(self) -> Navigation {
        self.session.original
    }
    pub(super) fn reject(&mut self, message: String) {
        self.error = Some(message);
    }

    pub(super) fn handle_key(
        &mut self,
        key: KeyEvent,
        assets: &AssetCatalogs,
    ) -> SampleBrowserKeyOutcome {
        self.scroll_offset = None;
        const PAGE: usize = 16;
        const MAX_QUERY: usize = 256;
        let request = match self.input.command(
            key,
            assets.sample_query(),
            assets.sample_cursor(),
            || assets.filtered_sample_count(),
            PAGE,
            MAX_QUERY,
        ) {
            FilterCommand::Query(text) => SampleRequest::Query(text),
            FilterCommand::Select(index) => SampleRequest::Select(index),
            FilterCommand::Action(action) => {
                use crate::commands::browser::SampleVerb;
                match action {
                    FilterListKeyOutcome::PreviewChanged
                    | FilterListKeyOutcome::SearchStarted
                    | FilterListKeyOutcome::Ignored => return SampleBrowserKeyOutcome::Done,
                    FilterListKeyOutcome::ToggleTransport => {
                        return SampleBrowserKeyOutcome::PlayOrStopPreview
                    }
                    FilterListKeyOutcome::CommitBrowser => return SampleBrowserKeyOutcome::Load,
                    FilterListKeyOutcome::CancelBrowser => return SampleBrowserKeyOutcome::Dismiss,
                    FilterListKeyOutcome::Unhandled => match SampleVerb::resolve(key) {
                        Some(SampleVerb::Audition) => {
                            return SampleBrowserKeyOutcome::SampleIntent(SampleIntent::Audition)
                        }
                        Some(SampleVerb::Reload) => SampleRequest::Reload,
                        Some(SampleVerb::Rescan) => SampleRequest::Rescan,
                        None => return SampleBrowserKeyOutcome::Done,
                    },
                }
            }
        };
        SampleBrowserKeyOutcome::SelectSample {
            request,
            accept: false,
        }
    }
}

impl OverlayStack {
    pub(crate) fn browser_view(
        &self,
        project: &Project,
        assets: &AssetCatalogs,
    ) -> Option<BrowserView> {
        let state = self.browser()?;
        let selected = assets.sample_cursor();
        let anchor = state.scroll_offset.unwrap_or(selected);
        const NEIGHBORS: usize = 30;
        let first = anchor.saturating_sub(NEIGHBORS);
        let local_scroll = state.scroll_offset.map(|off| off.saturating_sub(first));
        let entries = assets
            .visible_samples()
            .skip(first)
            .take(2 * NEIGHBORS + 1)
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
                let (rack_name, zone_name, mod_label) = project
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
                let rack_name = project.rack(rack).map_or("missing", |r| r.name.as_str());
                format!("Add new zone to {rack_name}")
            }
            BrowserTarget::Workflow => format!(
                "Choose for {}",
                self.browser_return_workflow()
                    .map_or("rack draft".into(), |d| d.sample_target_label(project))
            ),
            BrowserTarget::NewSampler => "Choose to create a Sampler Rack".into(),
        };
        let sample_meta_line = assets.prepared_sample().map(|sample| {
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
            query: assets.sample_query().to_owned(),
            searching: state.input.searching(),
            total: assets.sample_count(),
            filtered: assets.filtered_sample_count(),
            first,
            selected,
            scroll_offset: local_scroll,
            entries,
            loading: assets.sample_loading(),
            error: state
                .error
                .clone()
                .or_else(|| assets.sample_decode_error().map(str::to_owned)),
            sample: assets.prepared_sample().cloned(),
            sample_meta_line,
            status: if assets.pending_sample_action() == Some(SampleIntent::Accept) {
                "Preparing the chosen sample before acceptance…".into()
            } else if assets.pending_sample_action() == Some(SampleIntent::Audition) {
                "Preparing audition…".into()
            } else if assets.sample_loading() {
                "Loading waveform and metadata…".into()
            } else if state.input.searching() {
                "Filtering samples".into()
            } else if !assets.sample_query().is_empty() {
                "Filtered samples".into()
            } else {
                "Ready".into()
            },
            hints: Vec::new(),
        })
    }
}
