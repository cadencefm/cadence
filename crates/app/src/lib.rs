//! Headless Starfield-Lens-Radial-Sheet session controller (`App`) and unidirectional
//! `WorkspaceView` presentation projector for Cadence.

pub mod action;
pub mod apply;
pub mod authoring;
pub mod commands;
pub mod document;
pub mod host_io;
pub mod jam;
pub mod keys;
pub mod lens;
pub mod midi;
pub mod modal;
pub mod nav;
pub mod param_ops;
pub mod pointer_ops;
pub mod presets;
pub mod radial;
pub mod router;
pub mod score_walk;
pub mod sheet;
pub mod starfield;
pub mod view;

pub use action::{
    Action, AppOutcome, AudioInputConfig, AudioStreamConfig, AuditionCommand, HostCommand,
    ParamValueInput, SampleBufferOp, StateReport, SubgraphRef,
};
pub use authoring::AuthoringRegisters;
pub use commands::{ActiveSurface, CommandCategory, CommandIntent, UiCommand};
pub use document::{CoalesceKey, Document, MAX_UNDO_HISTORY};
pub use host_io::{
    is_subgraph_preset_file, AssetRootKind, BundleReport, CoreHostIo, GraphBundleReport, HostIo,
    MemoryHostIo, SampleCatalogEntry, SubgraphPresetEntry, TakeCatalogEntry, BUNDLE_EXTENSION,
    BUNDLE_PROJECT_FILE,
};
pub use jam::{JamController, CHROMATIC_JAM_KEYS};
pub use keys::{
    format_key_stroke, normalize_shifted_key, parse_key_stroke, CompassDir, DecodedKey, KeyCode,
    KeyEvent, KeyEventKind, KeyModifiers, KeySequence, KeyStep,
};
pub use lens::{
    lens_kind_for_body, LensController, LensKind, LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE,
    LENS_HANDLE_BUS_DESTINATION, LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_INSERT,
    LENS_HANDLE_BUS_STRIP, LENS_HANDLE_CLOSE, LENS_HANDLE_CORNER_MOON,
    LENS_HANDLE_CURVE_POINT_PILL, LENS_HANDLE_EUCLID_STEP, LENS_HANDLE_FADER,
    LENS_HANDLE_FILTER_MODE, LENS_HANDLE_HARMONY_OP, LENS_HANDLE_LOOP_REGION,
    LENS_HANDLE_MACRO_TARGET, LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_NOTE_GATE,
    LENS_HANDLE_ORBIT_PART, LENS_HANDLE_ORBIT_STANDBY, LENS_HANDLE_PAD_ZONE, LENS_HANDLE_PARAM_ROW,
    LENS_HANDLE_PHRASE_COMPOSE, LENS_HANDLE_PHRASE_GHOSTS, LENS_HANDLE_SAMPLER_LOOP_MODE,
    LENS_HANDLE_SCULPT, LENS_HANDLE_SEND_BAR, LENS_HANDLE_SLICE, LENS_HANDLE_TUPLET_BACKDROP,
    LENS_HANDLE_TUPLET_OPTION, LENS_HANDLE_ZERO_SNAP,
};
pub use midi::{
    FeedbackProtocol, MidiDispatchCtx, MidiFeedback, MidiMapping, MidiPadMode, MidiProfile,
    MidiSource, MidiState, MidiTarget, MidiTransportAction, MidiValueMode, TransportLedKind,
    MAX_MIDI_PROFILE_BYTES,
};
pub use modal::{ActiveOverlay, ConfirmAction, ConfirmButton, ConfirmDialog, ModalStack};
pub use nav::{LayoutRect, NavState};
pub use pointer_ops::{
    ContextRadialTarget, LensPointerOp, PointerNodeTarget, RadialActivateResult,
    CHROME_SLOT_AUDIO_HEALTH, CHROME_SLOT_BREADCRUMB, CHROME_SLOT_CLEAR_CLIPS, CHROME_SLOT_FOLLOW,
    CHROME_SLOT_KEY_SCALE, CHROME_SLOT_MODE, CHROME_SLOT_PLAY_STOP, CHROME_SLOT_RIBBON,
    CHROME_SLOT_SECTION, CHROME_SLOT_TEMPO, CHROME_SLOT_TITLE, CHROME_SLOT_VAMP,
    CHROME_SLOT_ZOOM_1X, CHROME_SLOT_ZOOM_FIT,
};
pub use presets::{factory_subgraph_presets, insert_starter_rig_into_project, starter_rig_label};
pub use radial::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SheetRequest,
    StarterRigKind, SubRingAttachTarget, SubRingKind, FLASH_SINGLE_CHAR_CAP, MAX_RADIAL_PETALS,
};
pub use score_walk::{
    parse_duration_in, parse_duration_on_bar_map, resolve_endpoint_audition_target, walk_score,
    walk_score_with_live, ScoreSectionSpan, ScoreTimeline,
};
pub use sheet::{
    ActivePreviewKind, PreviewSession, SheetBody, SheetKind, SheetLayout, SheetSession,
};
pub use starfield::{
    select_boot_hero, solve_starfield, solve_starfield_with_timeline, CausalRank, LensFrame,
    MoonCorner, StarfieldBounds, StarfieldLayout, StarfieldNode, StarfieldState, StarfieldWire,
    WireRouteKind, WorkspaceMode,
};
pub use view::{
    AdsrCurveLensView, ArrangementRibbonView, ArrangementSliverView, ArrangementSpanView,
    AudioTelemetry, BusFeederView, BusInsertBadgeView, BusMeterTelemetry, BusSendView,
    BusStripMixView, ComposeContinuationView, ComposePetalView, ConductorOrbitLensView,
    ConfirmView, CornerMoonCardView, CornerMoonsView, DspPlotKind, DspPlotView,
    DynamicsMeterTelemetry, KeyHint, LensBodyView, LensFlashBadgeView, LensView,
    MasterAuxSendArcView, MoonControlView, PhraseBloomLensView, PhraseGhostSpanView,
    PhraseSpanView, PolyrhythmMatrixLensView, SoundstageMacroLensView, StarfieldNodeView,
    StarfieldView, StarfieldWireView, TonnetzMoonView, TransformDiffLensView, TransportMoonView,
    WaveformSliceLensView, WorkspaceView,
};

use anyhow::{bail, ensure, Result};
use cadence_core::config::UserConfig;
use cadence_core::eval::{
    compile_audition_plan_in, compile_execution_plan_with_context, AuditionPlan, CompileContext,
    ExecutionPlan,
};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{
    ClusterEndpoint, GroupId, NodeBody, NodeId, ParamTarget, Project, WireId,
};
use cadence_core::runtime::MidiMessage;
use cadence_core::sampler::SampleData;
use cadence_core::score::ScoreWindow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Default auto-expiry duration (seconds) for transient status toasts.
pub const DEFAULT_TOAST_TTL_SECS: f32 = 3.5;

/// Auto-expiring transient status toast cleared by timer expiry or user navigation.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusToast {
    pub message: String,
    pub remaining_secs: f32,
}

/// Active audition kind managed by [`AuditionSession`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveAudition {
    Node(NodeId),
    Sample,
    TestTone,
}

/// Cohesive audition/preview lifecycle state owned by [`App`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditionSession {
    active: Option<ActiveAudition>,
    generation: u64,
}

impl AuditionSession {
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[inline]
    pub const fn active(&self) -> Option<ActiveAudition> {
        self.active
    }

    #[inline]
    pub const fn active_node(&self) -> Option<NodeId> {
        match self.active {
            Some(ActiveAudition::Node(nid)) => Some(nid),
            _ => None,
        }
    }

    #[inline]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    fn set_active(&mut self, next: Option<ActiveAudition>) {
        self.active = next;
        self.generation = self.generation.saturating_add(1);
    }
}

/// Live transport & audition controller state owned by [`App`].
#[derive(Clone, Debug, Default)]
pub struct TransportState {
    pub playing: bool,
    pub step: u64,
    pub step_fraction: f32,
    pub vamp: bool,
    pub follow: bool,
    pub record_armed: bool,
    pub cued_section: Option<(NodeId, Option<u8>)>,
    pub audition_node: Option<NodeId>,
}

/// Top-level headless Cadence session controller.
///
/// Composes focused single-responsibility controllers (`Document`, `NavState`,
/// `StarfieldState`, `LensController`, `ModalStack`, `JamController`,
/// `AuthoringRegisters`, `TransportState`, `AuditionSession`, `FilterGrooveCatalog`,
/// and `MidiState`) with zero shadow fields duplicating [`cadence_core::graph::ProjectGraph`]
/// state. All internal fields are `pub(crate)` behind invariant-preserving host getters and setters.
pub struct App {
    pub(crate) doc: Document,
    pub(crate) nav: NavState,
    pub(crate) starfield: StarfieldState,
    pub(crate) lens: LensController,
    pub(crate) modals: ModalStack,
    pub(crate) jam: JamController,
    pub(crate) authoring: AuthoringRegisters,
    pub(crate) transport: TransportState,
    pub(crate) audition: AuditionSession,
    pub(crate) preview: Option<PreviewSession>,
    pub(crate) pending_confirm_action: Option<ConfirmAction>,
    pub(crate) filter_grooves: FilterGrooveCatalog,
    pub(crate) midi: MidiState,
    pub(crate) live_values: BTreeMap<ParamTarget, f32>,
    pub(crate) config: UserConfig,
    pub(crate) host_io: Arc<dyn HostIo>,
    pub(crate) status: Option<String>,
    pub(crate) toast: Option<StatusToast>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self::from_project(Project::default(), Arc::new(CoreHostIo))
    }

    pub fn with_host_io(host_io: Arc<dyn HostIo>) -> Self {
        Self::from_project(Project::default(), host_io)
    }

    pub fn from_project(project: Project, host_io: Arc<dyn HostIo>) -> Self {
        Self::from_project_with_config(project, UserConfig::default(), host_io)
    }

    pub fn from_project_with_config(
        project: Project,
        config: UserConfig,
        host_io: Arc<dyn HostIo>,
    ) -> Self {
        let start = project.start_section;
        let starfield = StarfieldState::new(start, &project);
        let mut nav = NavState::new(start);
        nav.center_id = starfield.center_id;
        nav.focus = starfield.focus_id;
        let midi = MidiState::from_config(&config, host_io.as_ref());
        let filter_grooves = host_io.discover_filter_grooves(&[], None, &config);
        let mut app = Self {
            doc: Document::new(project),
            nav,
            starfield,
            lens: LensController::new(),
            modals: ModalStack::new(),
            jam: JamController::new(),
            authoring: AuthoringRegisters::default(),
            transport: TransportState::default(),
            audition: AuditionSession::default(),
            preview: None,
            pending_confirm_action: None,
            filter_grooves,
            midi,
            live_values: BTreeMap::new(),
            config,
            host_io,
            status: None,
            toast: None,
        };
        app.hydrate_loaded_samples();
        app
    }

    // -------------------------------------------------------------------------
    // Read-only host & view accessors
    // -------------------------------------------------------------------------

    #[inline]
    pub fn project(&self) -> &Project {
        self.doc.project()
    }

    #[inline]
    pub fn project_arc(&self) -> Arc<Project> {
        self.doc.project_arc()
    }

    #[inline]
    pub const fn revision(&self) -> u64 {
        self.doc.revision()
    }

    #[inline]
    pub fn dirty(&self) -> bool {
        self.doc.dirty()
    }

    #[inline]
    pub fn can_undo(&self) -> bool {
        self.doc.can_undo()
    }

    #[inline]
    pub fn undo_depth(&self) -> usize {
        self.doc.undo_depth()
    }

    #[inline]
    pub fn project_path(&self) -> Option<&Path> {
        self.doc.project_path()
    }

    #[inline]
    pub const fn sample_buffers(&self) -> &BTreeMap<NodeId, Arc<SampleData>> {
        self.doc.sample_buffers()
    }

    #[inline]
    pub fn sample_buffer(&self, node_id: NodeId) -> Option<&Arc<SampleData>> {
        self.doc.sample_buffer(node_id)
    }

    #[inline]
    pub const fn nav(&self) -> &NavState {
        &self.nav
    }

    #[inline]
    pub const fn starfield(&self) -> &StarfieldState {
        &self.starfield
    }

    #[inline]
    pub fn starfield_mut(&mut self) -> &mut StarfieldState {
        &mut self.starfield
    }

    #[inline]
    pub const fn lens(&self) -> &LensController {
        &self.lens
    }

    #[inline]
    pub fn lens_mut(&mut self) -> &mut LensController {
        &mut self.lens
    }

    #[inline]
    pub const fn filter_grooves(&self) -> &FilterGrooveCatalog {
        &self.filter_grooves
    }

    #[inline]
    pub(crate) fn reload_filter_grooves(&mut self) {
        self.filter_grooves =
            self.host_io
                .discover_filter_grooves(&[], self.doc.project_path(), &self.config);
    }

    #[inline]
    pub(crate) fn cached_timeline(&self) -> Arc<ScoreTimeline> {
        self.nav
            .view_cache
            .timeline(self.doc.project(), self.doc.revision(), &self.live_values)
    }

    #[inline]
    pub const fn workspace_mode(&self) -> WorkspaceMode {
        self.starfield.mode
    }

    #[inline]
    pub fn status_toast(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.message.as_str())
    }

    /// Show an auto-expiring transient status toast (cleared on timer expiry or user navigation).
    pub fn set_status_toast(&mut self, msg: impl Into<String>, ttl_secs: f32) {
        let ttl = if ttl_secs.is_finite() && ttl_secs > 0.0 {
            ttl_secs
        } else {
            DEFAULT_TOAST_TTL_SECS
        };
        let text = msg.into();
        self.status = Some(text.clone());
        self.toast = Some(StatusToast {
            message: text,
            remaining_secs: ttl,
        });
    }

    /// Advance the active status toast timer by `dt_secs`; returns `true` when it expires.
    pub fn tick_status_toast(&mut self, dt_secs: f32) -> bool {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return false;
        }
        let Some(toast) = &mut self.toast else {
            return false;
        };
        toast.remaining_secs -= dt_secs;
        if toast.remaining_secs <= 0.0 {
            if self.status.as_deref() == Some(toast.message.as_str()) {
                self.status = None;
            }
            self.toast = None;
            return true;
        }
        false
    }

    /// Dismiss any active transient status toast immediately (e.g., on user navigation).
    pub fn clear_status_toast(&mut self) {
        if let Some(toast) = self.toast.take() {
            if self.status.as_deref() == Some(toast.message.as_str()) {
                self.status = None;
            }
        }
    }

    /// Set or clear the hovered Arrangement Ribbon pass index (cross-illuminating Starfield nodes).
    #[inline]
    pub fn set_hovered_ribbon_span(&mut self, span_index: Option<usize>) {
        self.starfield.hovered_ribbon_span = span_index;
    }

    /// Set or clear the hovered Starfield wire (temporarily revealing collapsed broadcast wires).
    #[inline]
    pub fn set_hovered_wire(&mut self, wire_id: Option<WireId>) {
        self.starfield.hovered_wire = wire_id;
    }

    /// Toggle ephemeral browse-only unfolding of a folded group without dirtying `Document` or pushing Undo.
    #[inline]
    pub fn toggle_peek_folded_group(&mut self, group_id: GroupId) -> bool {
        self.starfield.toggle_ephemeral_peek_group(group_id)
    }

    /// Authoritative SPOT diving directly into `target_id`'s Full-Stage Lens while preserving
    /// `lens_stack` (including when diving from a Corner Moon or radial inside an active Lens).
    pub fn dive_lens_to(&mut self, target_id: NodeId) -> bool {
        let Some(node) = self.doc.project().graph.node(target_id) else {
            return false;
        };
        if self
            .starfield
            .active_lens()
            .is_some_and(|f| f.node_id == target_id)
        {
            self.starfield.clear_moon_focus();
            self.lens.clear_transient_overlays();
            return true;
        }
        let kind = lens_kind_for_body(&node.body);
        let is_section = matches!(node.body, NodeBody::Section(_));
        let prev_center = self.starfield.center_id;
        let prev_focus = self.starfield.focus_id;
        self.starfield
            .dive_lens(target_id, kind, prev_center, prev_focus);
        self.lens.on_enter_node(self.doc.project(), target_id);
        self.nav.center_id = target_id;
        self.nav.focus = ClusterEndpoint::Node(target_id);
        if is_section {
            self.nav.active_section = target_id;
        }
        true
    }

    /// Dive into the Full-Stage Lens for the current active Hero `center_id`,
    /// pushing exact `{ cam_zoom, pan_x, pan_y, center_id, focus_id }` onto `lens_stack`.
    pub fn dive_active_lens(&mut self) -> bool {
        let hero_id = self.starfield.center_id;
        self.dive_lens_to(hero_id)
    }

    /// Pop the active Lens frame, restoring exact pre-dive `{ cam_zoom, pan_x, pan_y, center_id, focus_id }`.
    pub fn pop_lens(&mut self) -> bool {
        self.lens.clear_transient_overlays();
        let Some(restored) = self.starfield.pop_lens() else {
            return false;
        };
        self.nav.center_id = restored.center_id;
        self.nav.focus = restored.focus_id;
        if let Some(frame) = self.starfield.active_lens() {
            let nid = frame.node_id;
            self.lens.on_enter_node(self.doc.project(), nid);
        }
        true
    }

    /// Pop all active Lens frames back to `Map` mode while keeping `nav` and `starfield` synchronized.
    pub fn pop_all_lenses_to_map(&mut self) -> bool {
        let Some(restored) = self.starfield.pop_all_to_map() else {
            return false;
        };
        self.nav.center_id = restored.center_id;
        self.nav.focus = restored.focus_id;
        self.lens.clear_transient_overlays();
        true
    }

    #[inline]
    pub const fn modals(&self) -> &ModalStack {
        &self.modals
    }

    #[inline]
    pub fn radial(&self) -> Option<&RadialSession> {
        self.modals.radial()
    }

    #[inline]
    pub fn sheet(&self) -> Option<&SheetSession> {
        self.modals.sheet()
    }

    #[inline]
    pub fn confirm(&self) -> Option<&ConfirmDialog> {
        self.modals.confirm()
    }

    #[inline]
    pub const fn jam(&self) -> &JamController {
        &self.jam
    }

    #[inline]
    pub const fn transport(&self) -> &TransportState {
        &self.transport
    }

    #[inline]
    pub const fn audition(&self) -> &AuditionSession {
        &self.audition
    }

    #[inline]
    pub const fn preview_session(&self) -> Option<&PreviewSession> {
        self.preview.as_ref()
    }

    #[inline]
    pub const fn midi(&self) -> &MidiState {
        &self.midi
    }

    #[inline]
    pub const fn live_values(&self) -> &BTreeMap<ParamTarget, f32> {
        &self.live_values
    }

    #[inline]
    pub const fn config(&self) -> &UserConfig {
        &self.config
    }

    #[inline]
    pub fn host_io(&self) -> &dyn HostIo {
        self.host_io.as_ref()
    }

    #[inline]
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// True when pre-RT audition or held Jam notes require active frame pacing.
    #[inline]
    pub fn has_live_activity(&self) -> bool {
        self.audition.is_active() || !self.jam.held.is_empty()
    }

    /// Start or replace the active audition session and emit a unified `HostCommand::Audition`.
    pub fn start_audition(&mut self, cmd: AuditionCommand) -> AppOutcome {
        let next = match &cmd {
            AuditionCommand::Stop => None,
            AuditionCommand::Node(nid) => Some(ActiveAudition::Node(*nid)),
            AuditionCommand::Sample(_) => Some(ActiveAudition::Sample),
            AuditionCommand::TestTone => Some(ActiveAudition::TestTone),
        };
        self.audition.set_active(next);
        self.transport.audition_node = self.audition.active_node();
        self.outcome_with_commands(vec![HostCommand::Audition(cmd)])
    }

    /// Stop any active node/sample/test-tone audition cleanly without starting song playback.
    pub fn stop_audition(&mut self) -> AppOutcome {
        self.start_audition(AuditionCommand::Stop)
    }

    // -------------------------------------------------------------------------
    // Controlled host-facing mutators & lifecycle setters
    // -------------------------------------------------------------------------

    #[inline]
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some(msg.into());
    }

    #[inline]
    pub fn clear_status(&mut self) {
        self.status = None;
    }

    #[inline]
    pub fn take_status(&mut self) -> Option<String> {
        self.status.take()
    }

    #[inline]
    pub fn prepend_status(&mut self, prefix: impl Into<String>) {
        let prefix = prefix.into();
        let existing = self
            .status
            .take()
            .filter(|s| self.toast.as_ref().map(|t| t.message.as_str()) != Some(s.as_str()));
        self.status = Some(match existing {
            Some(existing) => format!("{prefix} · {existing}"),
            None => prefix,
        });
    }

    #[inline]
    pub fn config_mut(&mut self) -> &mut UserConfig {
        &mut self.config
    }

    #[inline]
    pub fn set_config(&mut self, config: UserConfig) {
        self.config = config;
        self.reload_filter_grooves();
    }

    #[inline]
    pub fn save_config(&self) -> Result<PathBuf> {
        self.host_io.save_user_config(&self.config)
    }

    /// Persist updated GUI window geometry into `UserConfig` via `HostIo`.
    pub fn save_window_geometry(
        &mut self,
        width: u32,
        height: u32,
        maximized: bool,
        fullscreen: bool,
    ) {
        self.config.window_width = Some(width);
        self.config.window_height = Some(height);
        self.config.window_maximized = maximized;
        self.config.window_fullscreen = fullscreen;
        let _ = self.host_io.save_user_config(&self.config);
    }

    /// Release all sustained Jam voices (e.g. on focus loss or window close).
    #[inline]
    pub fn release_all_jam_notes(&mut self) -> Vec<HostCommand> {
        self.jam.release_all()
    }

    #[inline]
    pub fn set_project_path(&mut self, path: Option<PathBuf>) {
        self.doc.set_project_path(path);
        self.reload_filter_grooves();
    }

    #[inline]
    pub fn mark_saved(&mut self, path: Option<PathBuf>) {
        self.doc.mark_saved(path);
    }

    #[inline]
    pub fn install_sample_buffer(&mut self, node_id: NodeId, sample: Arc<SampleData>) {
        self.doc.install_sample_non_undoable(node_id, sample);
    }

    /// Replace the active project cleanly (e.g., startup load or crash recovery).
    pub fn replace_project_clean(
        &mut self,
        project: Project,
        path: Option<PathBuf>,
        mark_clean: bool,
    ) -> Result<u64> {
        let start = project.start_section;
        let rev = self.doc.replace_clean(project, path, mark_clean)?;
        self.reset_transient_for_new_project(start);
        self.hydrate_loaded_samples();
        Ok(rev)
    }

    #[inline]
    pub fn set_active_section(&mut self, section: NodeId) {
        self.nav.active_section = section;
    }

    #[inline]
    pub fn set_focus(&mut self, endpoint: ClusterEndpoint) {
        self.nav.focus = endpoint;
        self.starfield.focus_id = endpoint;
    }

    #[inline]
    pub fn sanitize_nav(&mut self) {
        let project = self.doc.project();
        self.nav.sanitize(project);
        self.starfield.sanitize(project);
    }

    #[inline]
    pub fn close_modal(&mut self) {
        let _ = self.rollback_preview_session();
        self.pending_confirm_action = None;
        self.lens.active_radial_target = None;
        self.modals.close();
    }

    /// Cancel an open [`ConfirmDialog`], restoring any underlying [`SheetSession`] suspended when
    /// the confirmation opened (e.g. `FileHub` or `TakeJournal`).
    pub fn confirm_cancel(&mut self) -> AppOutcome {
        self.pending_confirm_action = None;
        self.modals.cancel_confirm();
        self.empty_outcome()
    }

    /// Roll back any active `gs` Browser [`PreviewSession`] with zero trace, restoring
    /// the exact pre-browser document/nav/starfield state and stopping active audition.
    pub(crate) fn rollback_preview_session(&mut self) -> AppOutcome {
        let had_audition = self.audition.is_active();
        if let Some(session) = self.preview.take() {
            session.rollback(&mut self.doc, &mut self.nav, &mut self.starfield);
        }
        if had_audition {
            self.stop_audition()
        } else {
            self.empty_outcome()
        }
    }

    #[inline]
    pub fn set_midi_profile(&mut self, profile: MidiProfile) {
        self.config.midi_profile = profile.id.clone();
        self.midi.set_profile(profile);
    }

    // Host audio-bridge & replay transport sync setters:

    /// Synchronize live transport step & sub-step fraction from the real-time audio engine.
    ///
    /// While `self.transport.playing` is `true`, resolves the active unrolled section pass in
    /// `O(log passes)` against [`NavState`]'s revision-cached [`ScoreTimeline`] and updates
    /// `self.nav.active_section` without overwriting stopped manual section selection.
    #[inline]
    pub fn sync_transport_clock(&mut self, step: u64, step_fraction: f32) {
        self.transport.step = step;
        self.transport.step_fraction = step_fraction;
        if self.transport.playing {
            let timeline = self.cached_timeline();
            if let Some(span) = timeline.span_at_step(step) {
                self.nav.active_section = span.section_id;
            }
        }
    }

    #[inline]
    pub fn set_playing_from_host(&mut self, playing: bool) {
        self.transport.playing = playing;
    }

    #[inline]
    pub fn set_follow_from_host(&mut self, follow: bool) {
        self.transport.follow = follow;
    }

    #[inline]
    pub fn set_vamp_from_host(&mut self, vamp: bool) {
        self.transport.vamp = vamp;
    }

    #[inline]
    pub fn set_record_armed_from_host(&mut self, armed: bool) {
        self.transport.record_armed = armed;
    }

    #[inline]
    pub fn set_audition_node_from_host(&mut self, node: Option<NodeId>) {
        self.audition.set_active(node.map(ActiveAudition::Node));
        self.transport.audition_node = node;
    }

    #[inline]
    pub fn clear_audition_from_host(&mut self) {
        self.audition.set_active(None);
        self.transport.audition_node = None;
    }

    #[inline]
    pub fn set_cued_section_from_host(&mut self, cued: Option<(NodeId, Option<u8>)>) {
        self.transport.cued_section = cued;
    }

    /// Restore replayed take session state atomically.
    pub fn restore_replay_state(
        &mut self,
        active_section: Option<NodeId>,
        cued_section: Option<(NodeId, Option<u8>)>,
        vamp: bool,
        step: u64,
        live_values: BTreeMap<ParamTarget, f32>,
    ) {
        if let Some(sec) = active_section {
            if self.doc.project().graph.node(sec).is_some() {
                self.nav.active_section = sec;
            }
        }
        self.transport.cued_section =
            cued_section.filter(|(s, _)| self.doc.project().graph.node(*s).is_some());
        self.transport.vamp = vamp;
        self.transport.step = step;
        self.live_values = live_values;
    }

    /// Guard a destructive session operation with [`ConfirmDialog`] whenever `self.dirty()` is true.
    pub fn request_destructive(&mut self, action: ConfirmAction) -> AppOutcome {
        if self.dirty() {
            self.modals
                .open_confirm(ConfirmDialog::for_dirty_action(action));
            self.empty_outcome()
        } else {
            self.execute_confirm_action(action)
        }
    }

    /// Execute a confirmed destructive [`ConfirmAction`] immediately.
    pub(crate) fn execute_confirm_action(&mut self, action: ConfirmAction) -> AppOutcome {
        match action {
            ConfirmAction::Quit => {
                let mut out = self.empty_outcome();
                out.quit = true;
                out.commands.push(HostCommand::Quit);
                out
            }
            ConfirmAction::NewProject { title } => self.run_or_banner(Action::New { title }),
            ConfirmAction::LoadProject { path } => self.run_or_banner(Action::Load { path }),
            ConfirmAction::ImportExternal { path } => {
                self.run_or_banner(Action::ImportExternal { path })
            }
            ConfirmAction::LoadTake { path } => match self.load_and_replay_take(&path) {
                Ok(out) => out,
                Err(err) => {
                    self.status = Some(format!("Take load failed: {err:#}"));
                    self.empty_outcome()
                }
            },
        }
    }

    fn load_and_replay_take(&mut self, path: &Path) -> Result<AppOutcome> {
        let take = self.host_io.load_take(path)?;
        let states = take.replay_states()?;
        let (_, final_state) = states
            .last()
            .ok_or_else(|| anyhow::anyhow!("Take produced no replay states"))?;
        let title = take.header.title.clone();
        let event_count = take.events.len();
        self.replace_project_clean((*final_state.project).clone(), None, false)?;
        if let Some(sec) = final_state.active_section {
            if self.doc.project().graph.node(sec).is_some() {
                self.commit_center(sec);
            }
        }
        self.restore_replay_state(
            final_state.active_section,
            final_state
                .cued_section
                .map(|cued| (cued, final_state.cued_pass)),
            final_state.vamp,
            take.end_step,
            final_state.live_values.clone(),
        );
        self.status = Some(format!(
            "Loaded take '{title}' ({})",
            sheet::pluralize(event_count, "event", "events")
        ));
        let mut out = self.empty_outcome();
        out.samples_changed = true;
        out.non_param_mutation = true;
        Ok(out)
    }

    /// Compile the current [`Project`] (including live performance overrides and session
    /// [`FilterGrooveCatalog`]) into an executable [`ScoreWindow`].
    #[inline]
    pub fn compile_score(&self) -> Result<ScoreWindow> {
        Ok(self.compile_execution_plan(48_000)?.score)
    }

    /// Compile the current [`Project`] (including live performance overrides and session
    /// [`FilterGrooveCatalog`]) into a full [`ExecutionPlan`] at `sample_rate` Hz.
    #[inline]
    pub fn compile_execution_plan(&self, sample_rate: u32) -> Result<ExecutionPlan> {
        let ctx = CompileContext::with_filter_grooves(&self.filter_grooves);
        compile_execution_plan_with_context(
            self.doc.project(),
            Some(&self.live_values),
            sample_rate,
            &ctx,
        )
    }

    /// Compile the active isolated [`AuditionPlan`] when `transport.audition_node` is armed.
    pub fn compile_active_audition(&self) -> Result<Option<AuditionPlan>> {
        let ctx = CompileContext::with_filter_grooves(&self.filter_grooves);
        self.transport
            .audition_node
            .map(|nid| compile_audition_plan_in(self.doc.project(), nid, &ctx))
            .transpose()
    }

    /// Commit `node_id` as the Starfield Hero (`center_id`), preserving `cam_zoom`
    /// and updating `active_section` when committing onto a `Section`.
    #[inline]
    pub fn commit_center(&mut self, node_id: NodeId) {
        self.nav.commit_node(node_id, self.doc.project());
        self.starfield.promote_center(node_id);
    }

    /// Read a base `[0.0, 1.0]` normalized parameter value from the graph (including Section inheritance).
    #[inline]
    pub fn read_param_norm(&self, target: ParamTarget) -> Option<f32> {
        param_ops::read_param_norm(self.doc.project(), target)
    }

    /// Shared SPOT helper deleting or dissolving `nid` while popping any active Lens on `nid`.
    pub(crate) fn delete_or_dissolve_node(&mut self, nid: NodeId, dissolve: bool) -> AppOutcome {
        if self
            .starfield
            .active_lens()
            .is_some_and(|f| f.node_id == nid)
        {
            self.pop_lens();
        }
        let action = if dissolve {
            Action::DissolveNode { node: nid }
        } else {
            Action::DeleteNode { node: nid }
        };
        self.run_or_banner(action)
    }

    /// Shared SPOT helper toggling isolated node audition on the focused endpoint / Hero.
    pub(crate) fn toggle_focused_audition(&mut self) -> AppOutcome {
        let next = if self.transport.audition_node.is_some() {
            None
        } else {
            resolve_endpoint_audition_target(self.doc.project(), self.nav.focus)
                .or(Some(self.nav.center_id))
        };
        self.run_or_banner(Action::AuditionNode { node: next })
    }

    /// Shared SPOT helper toggling `Group` fold state and stepping focus/Hero out of newly folded groups.
    pub(crate) fn toggle_group_fold_and_step_out(&mut self, gid: GroupId) -> AppOutcome {
        let out = self.run_or_banner(Action::ToggleGroupFold { group: gid });
        let is_folded = self
            .doc
            .project()
            .graph
            .group(gid)
            .is_some_and(|g| g.folded);
        if is_folded {
            let center_inside = self
                .doc
                .project()
                .graph
                .group(gid)
                .is_some_and(|g| g.members.contains(&self.starfield.center_id));
            if center_inside {
                self.pop_all_lenses_to_map();
                let fallback = if self
                    .doc
                    .project()
                    .graph
                    .node(self.nav.active_section)
                    .is_some()
                {
                    self.nav.active_section
                } else {
                    self.doc
                        .project()
                        .graph
                        .master_bus_id()
                        .unwrap_or(self.doc.project().start_section)
                };
                self.commit_center(fallback);
            }
            self.set_focus(ClusterEndpoint::FoldedGroup(gid));
        } else if self.nav.focus == ClusterEndpoint::FoldedGroup(gid) {
            if let Some(m) = nav::primary_group_member(&self.doc.project().graph, gid) {
                self.set_focus(ClusterEndpoint::Node(m));
            }
        }
        out
    }

    /// Canonical machine/protocol mode name (`CONFIRM`, `SHEET`, `FLASH`, `RADIAL`, `JAM`, `LENS`, or `MAP`).
    pub fn mode_name(&self) -> &'static str {
        match self.modals.active() {
            Some(ActiveOverlay::Confirm(_)) => "CONFIRM",
            Some(ActiveOverlay::Sheet(_)) => "SHEET",
            Some(ActiveOverlay::Radial(r)) if matches!(r.kind, RadialKind::Flash { .. }) => "FLASH",
            Some(ActiveOverlay::Radial(_)) => "RADIAL",
            None if self.jam.is_open() => "JAM",
            None if self.starfield.mode == WorkspaceMode::Lens && self.lens.flash_open => "FLASH",
            None if self.starfield.mode == WorkspaceMode::Lens => "LENS",
            None => "MAP",
        }
    }

    /// Rich contextual Chrome Bar mode badge (`MAP`, `MAP · CURSOR`, `MOON · TL..BR`,
    /// `LENS · MIX`, `LENS · PHRASE`, `LENS · COMPOSE`, `LENS · ORBIT`, `LENS · BODE`, `LENS · SLICE`,
    /// `FLASH`, `RADIAL`, `JAM`, `SHEET`, `CONFIRM`).
    pub fn mode_badge(&self) -> &'static str {
        match self.modals.active() {
            Some(ActiveOverlay::Confirm(_)) => "CONFIRM",
            Some(ActiveOverlay::Sheet(_)) => "SHEET",
            Some(ActiveOverlay::Radial(r)) if matches!(r.kind, RadialKind::Flash { .. }) => "FLASH",
            Some(ActiveOverlay::Radial(_)) => "RADIAL",
            None if self.jam.is_open() => "JAM",
            None if self.starfield.focused_moon.is_some() => match self.starfield.focused_moon {
                Some(MoonCorner::TopLeft) => "MOON · TL",
                Some(MoonCorner::TopRight) => "MOON · TR",
                Some(MoonCorner::BottomLeft) => "MOON · BL",
                Some(MoonCorner::BottomRight) => "MOON · BR",
                None => "MAP",
            },
            None if self.starfield.mode == WorkspaceMode::Lens => {
                if self.lens.flash_open {
                    return "FLASH";
                }
                let Some(frame) = self.starfield.active_lens() else {
                    return "LENS";
                };
                match frame.lens_kind {
                    LensKind::PhraseBloom if self.lens.compose_mode => "LENS · COMPOSE",
                    LensKind::PhraseBloom => "LENS · PHRASE",
                    LensKind::SoundstageMacro => {
                        match self
                            .doc
                            .project()
                            .graph
                            .node(frame.node_id)
                            .map(|n| &n.body)
                        {
                            Some(NodeBody::Bus(_)) => "LENS · MIX",
                            _ => "LENS",
                        }
                    }
                    LensKind::ConductorOrbit => "LENS · ORBIT",
                    LensKind::BodeEq => "LENS · BODE",
                    LensKind::WaveformSlice => "LENS · SLICE",
                    _ => "LENS",
                }
            }
            None => {
                if self.starfield.focus_id != ClusterEndpoint::Node(self.starfield.center_id) {
                    "MAP · CURSOR"
                } else {
                    "MAP"
                }
            }
        }
    }

    /// Apply a typed [`Action`] with optional optimistic concurrency check (`expected_revision`).
    pub fn apply_checked(
        &mut self,
        expected_revision: Option<u64>,
        action: Action,
    ) -> Result<AppOutcome> {
        if let Some(exp) = expected_revision {
            let cur = self.doc.revision();
            ensure!(
                exp == cur,
                "Revision conflict: expected {exp}, current {cur}"
            );
        }
        self.apply(action)
    }

    /// Apply a typed [`Action`].
    pub fn apply(&mut self, action: Action) -> Result<AppOutcome> {
        apply::execute_action(self, action)
    }

    /// Route a single interactive [`KeyEvent`] (`sustain = true` for physical key press/release).
    pub fn handle_key(&mut self, key: KeyEvent) -> AppOutcome {
        router::dispatch_decoded_key(
            self,
            DecodedKey {
                event: key,
                sustain: true,
            },
        )
    }

    /// Replay a validated zero-delimiter [`KeySequence`] (`--key-script`, `--ctl keys`, MCP).
    pub fn handle_key_sequence(&mut self, sequence: &KeySequence) -> AppOutcome {
        let mut combined = self.empty_outcome();
        for &decoded in sequence.decoded() {
            let step_out = router::dispatch_decoded_key(self, decoded);
            combined.merge(step_out);
            if combined.quit {
                break;
            }
        }
        combined
    }

    /// Route an incoming hardware [`MidiMessage`] through MIDI Learn, profile/user mappings,
    /// performance pad modes, MMC transport, and live notes.
    pub fn handle_midi(&mut self, msg: MidiMessage) -> AppOutcome {
        let (resolved, learned_changed) = {
            let ctx = MidiDispatchCtx {
                project: self.doc.project(),
                focus: self.nav.focus,
                center_id: self.nav.center_id,
                pickup_enabled: self.config.midi_pickup,
                pad_mode: self.config.midi_pad_mode,
            };
            self.midi.process_message_in_ctx(msg, &ctx)
        };
        if learned_changed {
            self.config.midi_mappings = self.midi.bindings.clone();
            let _ = self.host_io.save_user_config(&self.config);
        }

        let mut out = self.empty_outcome();
        for ev in resolved {
            match ev {
                midi::ResolvedMidiEvent::SetParamNorm { target, norm } => {
                    out.merge(self.run_or_banner(Action::SetParam {
                        target,
                        value: ParamValueInput::Norm(norm),
                    }));
                }
                midi::ResolvedMidiEvent::NudgeParam { target, delta } => {
                    if let Some(action) =
                        param_ops::nudge_param_action(self.doc.project(), target, delta, false)
                    {
                        out.merge(self.run_or_banner(action));
                    }
                }
                midi::ResolvedMidiEvent::SetNodeMute { node, muted } => {
                    let next = muted.unwrap_or_else(|| {
                        !self.doc.project().graph.node(node).is_some_and(|n| n.muted)
                    });
                    out.merge(self.run_or_banner(Action::SetNodeMute { node, muted: next }));
                }
                midi::ResolvedMidiEvent::SetNodeSolo { node, solo } => {
                    let next = solo.unwrap_or_else(|| {
                        !self.doc.project().graph.node(node).is_some_and(|n| n.solo)
                    });
                    out.merge(self.run_or_banner(Action::SetNodeSolo { node, solo: next }));
                }
                midi::ResolvedMidiEvent::Transport(action) => match action {
                    MidiTransportAction::PlayPause => {
                        let next = !self.transport.playing;
                        out.merge(self.run_or_banner(Action::SetPlay { playing: next }));
                    }
                    MidiTransportAction::Stop => {
                        out.merge(self.run_or_banner(Action::SetPlay { playing: false }));
                        out.merge(self.run_or_banner(Action::SeekStep { step: 0 }));
                    }
                    MidiTransportAction::ToggleVamp => {
                        let next = !self.transport.vamp;
                        out.merge(self.run_or_banner(Action::SetVamp { enabled: next }));
                    }
                    MidiTransportAction::ToggleFollow => {
                        let next = !self.transport.follow;
                        out.merge(self.run_or_banner(Action::SetFollow { enabled: next }));
                    }
                    MidiTransportAction::ToggleRecord => {
                        out.merge(self.run_or_banner(Action::ToggleAudioRecord { armed: None }));
                    }
                    MidiTransportAction::ToggleAudition => {
                        out.merge(self.toggle_focused_audition());
                    }
                    MidiTransportAction::CueSection(idx) => {
                        let tl = self.cached_timeline();
                        if let Some(sp) = tl.spans.get(usize::from(idx)) {
                            out.merge(self.run_or_banner(Action::CueSection {
                                section: Some(sp.section_id),
                                pass: Some(sp.pass),
                            }));
                        }
                    }
                },
                midi::ResolvedMidiEvent::LiveNoteOn {
                    channel,
                    note,
                    velocity,
                } => {
                    out.merge(router::lens_jam_exec::route_midi_note(
                        self,
                        channel,
                        note,
                        Some(velocity),
                    ));
                }
                midi::ResolvedMidiEvent::LiveNoteOff { channel, note } => {
                    out.merge(router::lens_jam_exec::route_midi_note(
                        self, channel, note, None,
                    ));
                }
            }
        }
        out
    }

    /// Compute the semantic bi-directional hardware [`MidiFeedback`] state for the active controller profile.
    pub fn midi_feedback_frame(&self) -> Vec<MidiFeedback> {
        let timeline = self.cached_timeline();
        let mut held_notes: Vec<u8> = self
            .jam
            .held
            .values()
            .flat_map(|v| v.midi_notes.iter().copied())
            .collect();
        held_notes.sort_unstable();
        held_notes.dedup();
        self.midi.build_feedback_snapshot(
            self.doc.project(),
            &timeline,
            self.nav.focus,
            self.nav.center_id,
            self.transport.playing,
            self.transport.vamp,
            self.transport.record_armed,
            self.transport.audition_node.is_some(),
            self.transport.cued_section,
            self.transport.step,
            self.config.midi_pad_mode,
            &held_notes,
        )
    }

    /// Drain only newly changed [`MidiFeedback`] events (plus one-time `InitDawMode` on `ArturiaDaw`).
    pub fn poll_midi_feedback(&mut self) -> Vec<MidiFeedback> {
        let snap = self.midi_feedback_frame();
        self.midi.diff_feedback(snap)
    }

    /// Persist the active controller [`MidiProfile`] (merged with learned user bindings) via `HostIo`.
    pub fn save_midi_profile(&self, path: &Path) -> Result<()> {
        let merged = self.midi.export_merged_profile();
        let bytes = merged.to_json_bytes()?;
        self.host_io
            .write_atomic(path, MAX_MIDI_PROFILE_BYTES, &bytes)
    }

    /// Load and activate a custom `.midi.json` [`MidiProfile`] via `HostIo` and persist `config`.
    pub fn load_midi_profile(&mut self, path: &Path) -> Result<()> {
        let bytes = self.host_io.read_bounded(path, MAX_MIDI_PROFILE_BYTES)?;
        let profile = MidiProfile::from_json_bytes(&bytes)?;
        self.config.midi_profile = profile.id.clone();
        self.config.midi_profile_path = Some(path.to_path_buf());
        self.midi.set_profile(profile);
        let _ = self.host_io.save_user_config(&self.config);
        Ok(())
    }

    /// Advance the headless transport clock by a musical duration (`"2 bars"`, `"4 beats"`, `"16 steps"`).
    pub fn advance(&mut self, duration_text: &str) -> Result<u64> {
        let tl = self.cached_timeline();
        let prev_step = self.transport.step;
        let delta = if self.transport.vamp {
            let ts = tl
                .span_at_step(prev_step)
                .or_else(|| tl.find_section_span(self.nav.active_section, None))
                .map(|sp| sp.resolved.time_signature)
                .or_else(|| {
                    self.doc
                        .project()
                        .resolve_section(self.nav.active_section)
                        .ok()
                        .map(|r| r.time_signature)
                })
                .unwrap_or(self.doc.project().meta.time_signature);
            parse_duration_in(duration_text, ts)?
        } else {
            parse_duration_on_bar_map(duration_text, &tl.bar_map, prev_step)?
        };

        self.transport.step = prev_step.saturating_add(delta);
        if let Some((cued_sid, cued_pass)) = self.transport.cued_section.take() {
            if let Some(sp) = tl.find_section_span(cued_sid, cued_pass) {
                self.transport.step = sp.start_step;
                self.nav.active_section = cued_sid;
            }
        } else if self.transport.vamp {
            if let Some(sp) = tl
                .span_at_step(prev_step)
                .or_else(|| tl.find_section_span(self.nav.active_section, None))
            {
                let span_len = sp.steps.max(1);
                let rel = prev_step
                    .saturating_sub(sp.start_step)
                    .saturating_add(delta)
                    % span_len;
                self.transport.step = sp.start_step.saturating_add(rel);
                self.nav.active_section = sp.section_id;
            }
        } else if self.transport.follow {
            if let Some(sp) = tl.span_at_step(self.transport.step) {
                self.nav.active_section = sp.section_id;
            }
        }
        Ok(self.transport.step)
    }

    /// Project an immutable [`WorkspaceView`] frame snapshot for `cadence-gui` or headless inspection.
    #[inline]
    pub fn workspace_view(&self, telemetry: &AudioTelemetry) -> WorkspaceView {
        view::projector::project_workspace(self, telemetry)
    }

    pub(crate) fn open_sheet_request(&mut self, req: SheetRequest) {
        use sheet::{builders, catalogs};
        let _ = self.rollback_preview_session();
        let sheet = match req {
            SheetRequest::Settings => builders::build_settings_sheet(
                0,
                &self.config,
                &self.midi,
                self.doc.project(),
                self.host_io.as_ref(),
            ),
            SheetRequest::Devices => builders::build_devices_sheet(
                0,
                &self.config,
                &self.midi,
                self.doc.project(),
                self.host_io.as_ref(),
            ),
            SheetRequest::SampleBrowser { target_sampler } => {
                self.preview = Some(PreviewSession::capture(&self.doc, &self.nav));
                catalogs::build_browser_sheet(
                    0,
                    target_sampler,
                    self.doc.project_path(),
                    &self.config,
                    self.host_io.as_ref(),
                )
            }
            SheetRequest::PresetBrowser => {
                self.preview = Some(PreviewSession::capture(&self.doc, &self.nav));
                catalogs::build_browser_sheet(
                    1,
                    None,
                    self.doc.project_path(),
                    &self.config,
                    self.host_io.as_ref(),
                )
            }
            SheetRequest::FileHub => catalogs::build_file_hub_sheet_with_io(
                0,
                self.doc.project_path(),
                &self.config,
                None,
                self.host_io.as_ref(),
            ),
            SheetRequest::SongProperties => {
                builders::build_song_properties_sheet(self.doc.project())
            }
            SheetRequest::TakeJournal => {
                catalogs::build_take_journal_sheet(self.doc.project_path(), self.host_io.as_ref())
            }
            SheetRequest::CommandPalette => {
                catalogs::build_command_palette_sheet(self.doc.project())
            }
            SheetRequest::Help => catalogs::build_help_sheet(),
        };
        self.modals.open_sheet(sheet);
    }

    pub(crate) fn load_sample_via_host(&self, path_or_label: &str) -> Result<Arc<SampleData>> {
        let lib = self
            .host_io
            .discover_samples(&[], self.doc.project_path(), &self.config);
        if let Some(resolved) = lib.resolve_path_with(path_or_label, |p| self.host_io.is_file(p)) {
            return self
                .host_io
                .load_sample_file(&resolved, Some(path_or_label.to_string()));
        }
        if let Some(proj_dir) = self.doc.project_path().and_then(Path::parent) {
            let rel = proj_dir.join(path_or_label);
            if self.host_io.is_file(&rel) {
                return self
                    .host_io
                    .load_sample_file(&rel, Some(path_or_label.to_string()));
            }
        }
        let direct = Path::new(path_or_label);
        if self.host_io.is_file(direct) {
            return self
                .host_io
                .load_sample_file(direct, Some(path_or_label.to_string()));
        }
        bail!("Sample not found: {path_or_label}")
    }

    /// Non-destructively hydrate PCM sample buffers for all `Sampler` nodes in the active project
    /// without applying sample defaults, pushing Undo entries, or marking the document dirty.
    pub fn hydrate_loaded_samples(&mut self) {
        let sampler_paths: Vec<(NodeId, String)> = self
            .doc
            .project()
            .graph
            .nodes()
            .iter()
            .filter_map(|(&nid, n)| match &n.body {
                NodeBody::Sampler(sm) => sm.path.as_ref().map(|p| (nid, p.clone())),
                _ => None,
            })
            .collect();
        let mut loaded = BTreeMap::new();
        for (nid, path) in sampler_paths {
            if let Ok(sample) = self.load_sample_via_host(&path) {
                loaded.insert(nid, sample);
            }
        }
        self.doc.hydrate_loaded_samples(loaded);
    }

    pub(crate) fn reset_transient_for_new_project(&mut self, start_section: NodeId) {
        self.starfield = StarfieldState::new(start_section, self.doc.project());
        self.nav = NavState::new(start_section);
        self.nav.center_id = self.starfield.center_id;
        self.nav.focus = self.starfield.focus_id;
        self.lens = LensController::new();
        self.modals.close();
        self.jam.open = false;
        self.jam.held.clear();
        self.live_values.clear();
        self.transport = TransportState::default();
        self.audition = AuditionSession::default();
        self.preview = None;
        self.pending_confirm_action = None;
        self.toast = None;
        self.reload_filter_grooves();
    }

    pub(crate) fn empty_outcome(&self) -> AppOutcome {
        AppOutcome {
            revision: self.doc.revision(),
            dirty: self.doc.dirty(),
            ..AppOutcome::default()
        }
    }

    pub(crate) fn outcome_with_commands(&self, commands: Vec<HostCommand>) -> AppOutcome {
        AppOutcome {
            revision: self.doc.revision(),
            dirty: self.doc.dirty(),
            commands,
            ..AppOutcome::default()
        }
    }

    pub(crate) fn run_or_banner(&mut self, action: Action) -> AppOutcome {
        if matches!(&action, Action::Save { path: None }) && self.doc.project_path().is_none() {
            self.status =
                Some("Save requires a destination path when project has not been saved yet".into());
            return self.outcome_with_commands(vec![HostCommand::PromptSaveProject]);
        }
        match self.apply(action) {
            Ok(out) => out,
            Err(err) => {
                self.status = Some(format!("{err:#}"));
                self.empty_outcome()
            }
        }
    }
}
