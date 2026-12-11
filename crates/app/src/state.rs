//! Cohesive state sub-structs, workspace modality, and unified [`OverlayStack`] owned by [`App`].
use crate::{
    arrangement, browser, file_hub, groove_browser, midi, overrides, palette, picker,
    preset_browser, radial, song_props, value_editor, ArrangeView, ConfirmAction, Draft, MixerSlot,
    Navigation, RackTab, SettingsDirKind, WorkflowDraft,
};
use cadence_core::arrangement_view::EventKey;
use cadence_core::assets::SampleIssue;
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::material::Id;
use cadence_core::mixer::RackRef;
use cadence_core::presets::PresetCatalog;
use cadence_core::sampler::{SampleData, SampleLibrary};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Instant;

/// Minimum and maximum vertical row-height zoom for the Arrange deck.
pub const ARRANGE_V_ZOOM_MIN: f32 = 0.5;
pub const ARRANGE_V_ZOOM_MAX: f32 = 2.5;
/// Minimum and maximum vertical pitch-lane zoom for the Pattern deck.
pub const PATTERN_V_ZOOM_MIN: f32 = 0.5;
pub const PATTERN_V_ZOOM_MAX: f32 = 2.5;
/// Minimum and maximum vertical waveform amplitude magnification for the Sample deck.
pub const SAMPLE_V_ZOOM_MIN: f32 = 0.5;
pub const SAMPLE_V_ZOOM_MAX: f32 = 4.0;
/// Minimum and maximum horizontal and vertical zoom for the Graph and Patchbay decks.
pub const GRAPH_ZOOM_MIN: f32 = 0.65;
pub const GRAPH_ZOOM_MAX: f32 = 1.75;
pub const GRAPH_V_ZOOM_MIN: f32 = 0.65;
pub const GRAPH_V_ZOOM_MAX: f32 = 1.75;

/// Sanitize and clamp a zoom scale factor, falling back to `1.0` on non-finite or non-positive inputs.
pub fn sanitize_zoom(val: f32, min: f32, max: f32) -> f32 {
    if val.is_finite() && val > 0.0 {
        val.clamp(min, max)
    } else {
        1.0
    }
}

/// Base workspace deck modality, strictly orthogonal to [`OverlayStack`].
/// Pushing or popping transient overlays (`Radial`, `ValueInput`, `Palette`, `Help`, `Confirm`, etc.)
/// never overwrites the underlying `WorkspaceMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WorkspaceMode {
    /// Modeless studio workspace: all parameters, faders, knobs, handles, clips, and notes are always live.
    #[default]
    Normal,
    /// Live performance Jam instrument mode (`G` Pie or `Cmd/Ctrl+J`).
    Jam,
}

/// Single authoritative overlay / modal / radial frame pushed onto [`OverlayStack`].
pub(crate) enum ActiveOverlay {
    Confirm(ConfirmAction),
    ValueInput(Box<value_editor::ValueInput>),
    Radial(Box<radial::RadialMenuState>),
    Picker(Box<picker::Picker>),
    Create {
        cursor: usize,
        origin: Option<Navigation>,
    },
    Authoring {
        draft: Box<Draft>,
        origin: Option<Navigation>,
    },
    Workflow {
        draft: Box<WorkflowDraft>,
        origin: Option<Navigation>,
    },
    Browser(Box<browser::BrowserState>),
    PresetBrowser(Box<preset_browser::PresetBrowserState>),
    GrooveBrowser(Box<groove_browser::GrooveBrowserState>),
    SongProperties(song_props::SongPropertiesState),
    Palette(Box<palette::PaletteState>),
    FileHub(Box<file_hub::FileHubState>),
    Search {
        query: String,
        origin: Option<Navigation>,
    },
    ArrangementInspect,
    Help,
    Settings,
    Inspect,
    Assets,
}

/// Hierarchical stack of open overlays (`Radial -> ValueInput`, `Workflow -> Browser`,
/// `SongProperties -> Picker`, `FileHub -> Confirm`, `Tutorial -> Palette -> Inspect`, etc.).
#[derive(Default)]
pub(crate) struct OverlayStack {
    stack: Vec<ActiveOverlay>,
    pending_confirm: Option<ConfirmAction>,
}

impl OverlayStack {
    #[inline]
    pub(crate) fn set_pending_confirm(&mut self, action: ConfirmAction) {
        self.pending_confirm = Some(action);
    }

    #[inline]
    pub(crate) fn take_pending_confirm(&mut self) -> Option<ConfirmAction> {
        self.pending_confirm.take()
    }

    #[inline]
    pub(crate) fn clear_pending_confirm(&mut self) {
        self.pending_confirm = None;
    }
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    #[inline]
    pub(crate) fn top(&self) -> Option<&ActiveOverlay> {
        self.stack.last()
    }

    #[inline]
    pub(crate) fn top_mut(&mut self) -> Option<&mut ActiveOverlay> {
        self.stack.last_mut()
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<ActiveOverlay> {
        self.stack.pop()
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.stack.clear();
    }

    fn pop_transient_menus(&mut self) {
        while matches!(
            self.top(),
            Some(ActiveOverlay::Radial(_) | ActiveOverlay::Palette(_))
        ) {
            self.stack.pop();
        }
    }

    /// Push a confirmation dialog on top of any active sheet (replacing an existing top `Confirm`).
    pub(crate) fn open_confirm(&mut self, action: ConfirmAction) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.stack.pop();
        }
        if let Some(ActiveOverlay::Confirm(cur)) = self.top_mut() {
            *cur = action;
        } else {
            self.stack.push(ActiveOverlay::Confirm(action));
        }
    }

    /// Push an exact `ValueInput` prompt on top of the active stack (preserving an open
    /// `Radial`, `SongProperties`, or `Settings` sheet directly underneath!).
    pub(crate) fn open_value_input(&mut self, state: Box<value_editor::ValueInput>) {
        if let Some(ActiveOverlay::ValueInput(cur)) = self.top_mut() {
            *cur = state;
        } else {
            self.stack.push(ActiveOverlay::ValueInput(state));
        }
    }

    /// Open or re-anchor a Capsule Radial (`;`, `Right-Click`, `g`, `t`, `z`, `v`, `Stage`, `Interpolation`).
    pub(crate) fn open_radial(&mut self, radial_overlay: ActiveOverlay) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.stack.pop();
        }
        self.stack.push(radial_overlay);
    }

    pub(crate) fn close_radial(&mut self) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.stack.pop();
        }
    }

    /// Open a `Picker` on top of any non-transient sheet (preserving `SongProperties` / `Tutorial` underneath).
    pub(crate) fn open_picker(&mut self, p: Box<picker::Picker>) {
        self.pop_transient_menus();
        if let Some(ActiveOverlay::Picker(cur)) = self.top_mut() {
            *cur = p;
        } else {
            self.stack.push(ActiveOverlay::Picker(p));
        }
    }

    /// Open the Sample Browser, nesting cleanly above `Workflow` when present.
    pub(crate) fn open_browser(&mut self, state: Box<browser::BrowserState>) {
        self.pop_transient_menus();
        if matches!(self.top(), Some(ActiveOverlay::Workflow { .. })) {
            self.stack.push(ActiveOverlay::Browser(state));
        } else {
            self.stack.clear();
            self.stack.push(ActiveOverlay::Browser(state));
        }
    }

    /// Open the Action Palette.
    pub(crate) fn open_palette(&mut self, state: Box<palette::PaletteState>) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.stack.pop();
        }
        if let Some(ActiveOverlay::Palette(cur)) = self.top_mut() {
            *cur = state;
        } else {
            self.stack.clear();
            self.stack.push(ActiveOverlay::Palette(state));
        }
    }

    /// Open a top-level modal sheet (`FileHub`, `Settings`, `SongProperties`, `PresetBrowser`,
    /// `GrooveBrowser`, `Create`, `Authoring`, `Workflow`, `Search`, `ArrangementInspect`,
    /// `Help`, `Inspect`, `Assets`).
    pub(crate) fn open_sheet(&mut self, sheet: ActiveOverlay) {
        self.stack.clear();
        self.stack.push(sheet);
    }

    pub(crate) fn is_preview_browser(&self) -> bool {
        matches!(
            self.top(),
            Some(ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_))
        )
    }

    pub(crate) fn preview_original_dirty(&self) -> Option<bool> {
        self.stack.iter().rev().find_map(|o| match o {
            ActiveOverlay::PresetBrowser(pb) => Some(pb.session.original_dirty),
            ActiveOverlay::GrooveBrowser(gb) => Some(gb.session.original_dirty),
            _ => None,
        })
    }

    pub(crate) fn confirm(&self) -> Option<&ConfirmAction> {
        match self.top() {
            Some(ActiveOverlay::Confirm(c)) => Some(c),
            _ => None,
        }
    }

    pub(crate) fn take_confirm(&mut self) -> Option<ConfirmAction> {
        if matches!(self.top(), Some(ActiveOverlay::Confirm(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::Confirm(c)) => Some(c),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    /// Return the active `RadialMenuState` when `Radial` is on top OR directly beneath `ValueInput` (`=`).
    pub(crate) fn radial(&self) -> Option<&radial::RadialMenuState> {
        match self.stack.as_slice() {
            [.., ActiveOverlay::Radial(r)] => Some(r),
            [.., ActiveOverlay::Radial(r), ActiveOverlay::ValueInput(_)] => Some(r),
            _ => None,
        }
    }

    pub(crate) fn radial_mut(&mut self) -> Option<&mut radial::RadialMenuState> {
        match self.stack.as_mut_slice() {
            [.., ActiveOverlay::Radial(r)] => Some(r),
            [.., ActiveOverlay::Radial(r), ActiveOverlay::ValueInput(_)] => Some(r),
            _ => None,
        }
    }

    /// Return `(radial, Some(value_input))` when `ValueInput` is stacked directly on top of `Radial`.
    pub(crate) fn radial_with_inline_value_input(
        &self,
    ) -> Option<(&radial::RadialMenuState, Option<&value_editor::ValueInput>)> {
        match self.stack.as_slice() {
            [.., ActiveOverlay::Radial(r)] => Some((r, None)),
            [.., ActiveOverlay::Radial(r), ActiveOverlay::ValueInput(v)] => Some((r, Some(v))),
            _ => None,
        }
    }

    pub(crate) fn picker(&self) -> Option<&picker::Picker> {
        match self.top() {
            Some(ActiveOverlay::Picker(p)) => Some(p),
            _ => None,
        }
    }

    pub(crate) fn picker_mut(&mut self) -> Option<&mut picker::Picker> {
        match self.top_mut() {
            Some(ActiveOverlay::Picker(p)) => Some(p),
            _ => None,
        }
    }

    pub(crate) fn take_picker(&mut self) -> Option<Box<picker::Picker>> {
        if matches!(self.top(), Some(ActiveOverlay::Picker(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::Picker(p)) => Some(p),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn authoring_mut(&mut self) -> Option<&mut Draft> {
        match self.top_mut() {
            Some(ActiveOverlay::Authoring { draft, .. }) => Some(draft),
            _ => None,
        }
    }

    pub(crate) fn take_authoring(&mut self) -> Option<(Box<Draft>, Option<Navigation>)> {
        if matches!(self.top(), Some(ActiveOverlay::Authoring { .. })) {
            match self.stack.pop() {
                Some(ActiveOverlay::Authoring { draft, origin }) => Some((draft, origin)),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn workflow(&self) -> Option<&WorkflowDraft> {
        match self.top() {
            Some(ActiveOverlay::Workflow { draft, .. }) => Some(draft),
            _ => None,
        }
    }

    pub(crate) fn workflow_mut(&mut self) -> Option<&mut WorkflowDraft> {
        match self.top_mut() {
            Some(ActiveOverlay::Workflow { draft, .. }) => Some(draft),
            _ => None,
        }
    }

    pub(crate) fn take_workflow(&mut self) -> Option<(Box<WorkflowDraft>, Option<Navigation>)> {
        if matches!(self.top(), Some(ActiveOverlay::Workflow { .. })) {
            match self.stack.pop() {
                Some(ActiveOverlay::Workflow { draft, origin }) => Some((draft, origin)),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn create_cursor(&self) -> usize {
        match self.top() {
            Some(ActiveOverlay::Create { cursor, .. }) => *cursor,
            _ => 0,
        }
    }

    pub(crate) fn create_cursor_mut(&mut self) -> Option<&mut usize> {
        match self.top_mut() {
            Some(ActiveOverlay::Create { cursor, .. }) => Some(cursor),
            _ => None,
        }
    }

    pub(crate) fn take_top_origin(&mut self) -> Option<Navigation> {
        match self.top_mut() {
            Some(
                ActiveOverlay::Create { origin, .. }
                | ActiveOverlay::Authoring { origin, .. }
                | ActiveOverlay::Workflow { origin, .. }
                | ActiveOverlay::Search { origin, .. },
            ) => origin.take(),
            _ => None,
        }
    }

    pub(crate) fn browser(&self) -> Option<&browser::BrowserState> {
        match self.top() {
            Some(ActiveOverlay::Browser(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn browser_mut(&mut self) -> Option<&mut browser::BrowserState> {
        match self.top_mut() {
            Some(ActiveOverlay::Browser(state)) => Some(state),
            _ => None,
        }
    }

    /// Inspect a suspended `Workflow` directly underneath an open `Browser`, if any.
    pub(crate) fn browser_return_workflow(&self) -> Option<&WorkflowDraft> {
        match self.stack.as_slice() {
            [.., ActiveOverlay::Workflow { draft, .. }, ActiveOverlay::Browser(_)] => Some(draft),
            _ => None,
        }
    }

    pub(crate) fn take_browser(&mut self) -> Option<Box<browser::BrowserState>> {
        if matches!(self.top(), Some(ActiveOverlay::Browser(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::Browser(state)) => Some(state),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn value_input(&self) -> Option<&value_editor::ValueInput> {
        match self.top() {
            Some(ActiveOverlay::ValueInput(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn value_input_mut(&mut self) -> Option<&mut value_editor::ValueInput> {
        match self.top_mut() {
            Some(ActiveOverlay::ValueInput(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn take_value_input(&mut self) -> Option<Box<value_editor::ValueInput>> {
        if matches!(self.top(), Some(ActiveOverlay::ValueInput(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::ValueInput(state)) => Some(state),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn file_hub(&self) -> Option<&file_hub::FileHubState> {
        match self.top() {
            Some(ActiveOverlay::FileHub(h)) => Some(h),
            _ => None,
        }
    }

    pub(crate) fn file_hub_mut(&mut self) -> Option<&mut file_hub::FileHubState> {
        match self.top_mut() {
            Some(ActiveOverlay::FileHub(h)) => Some(h),
            _ => None,
        }
    }

    /// Find `FileHubState` anywhere on the stack (e.g. when `PresetBrowser` or `Confirm` is stacked).
    pub(crate) fn any_file_hub_mut(&mut self) -> Option<&mut file_hub::FileHubState> {
        self.stack.iter_mut().rev().find_map(|o| match o {
            ActiveOverlay::FileHub(h) => Some(&mut **h),
            _ => None,
        })
    }

    pub(crate) fn take_file_hub(&mut self) -> Option<Box<file_hub::FileHubState>> {
        if matches!(self.top(), Some(ActiveOverlay::FileHub(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::FileHub(h)) => Some(h),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn preset_browser(&self) -> Option<&preset_browser::PresetBrowserState> {
        match self.top() {
            Some(ActiveOverlay::PresetBrowser(pb)) => Some(pb),
            _ => None,
        }
    }

    pub(crate) fn preset_browser_mut(&mut self) -> Option<&mut preset_browser::PresetBrowserState> {
        match self.top_mut() {
            Some(ActiveOverlay::PresetBrowser(pb)) => Some(pb),
            _ => None,
        }
    }

    pub(crate) fn take_preset_browser(
        &mut self,
    ) -> Option<Box<preset_browser::PresetBrowserState>> {
        if matches!(self.top(), Some(ActiveOverlay::PresetBrowser(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::PresetBrowser(pb)) => Some(pb),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn groove_browser(&self) -> Option<&groove_browser::GrooveBrowserState> {
        match self.top() {
            Some(ActiveOverlay::GrooveBrowser(gb)) => Some(gb),
            _ => None,
        }
    }

    pub(crate) fn groove_browser_mut(&mut self) -> Option<&mut groove_browser::GrooveBrowserState> {
        match self.top_mut() {
            Some(ActiveOverlay::GrooveBrowser(gb)) => Some(gb),
            _ => None,
        }
    }

    pub(crate) fn take_groove_browser(
        &mut self,
    ) -> Option<Box<groove_browser::GrooveBrowserState>> {
        if matches!(self.top(), Some(ActiveOverlay::GrooveBrowser(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::GrooveBrowser(gb)) => Some(gb),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn song_props(&self) -> Option<&song_props::SongPropertiesState> {
        match self.top() {
            Some(ActiveOverlay::SongProperties(sp)) => Some(sp),
            _ => None,
        }
    }

    pub(crate) fn song_props_mut(&mut self) -> Option<&mut song_props::SongPropertiesState> {
        match self.top_mut() {
            Some(ActiveOverlay::SongProperties(sp)) => Some(sp),
            _ => None,
        }
    }

    pub(crate) fn palette(&self) -> Option<&palette::PaletteState> {
        match self.top() {
            Some(ActiveOverlay::Palette(p)) => Some(p),
            _ => None,
        }
    }

    pub(crate) fn palette_mut(&mut self) -> Option<&mut palette::PaletteState> {
        match self.top_mut() {
            Some(ActiveOverlay::Palette(p)) => Some(p),
            _ => None,
        }
    }

    pub(crate) fn take_palette(&mut self) -> Option<Box<palette::PaletteState>> {
        if matches!(self.top(), Some(ActiveOverlay::Palette(_))) {
            match self.stack.pop() {
                Some(ActiveOverlay::Palette(p)) => Some(p),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(crate) fn search_query(&self) -> Option<&str> {
        match self.top() {
            Some(ActiveOverlay::Search { query, .. }) => Some(query.as_str()),
            _ => None,
        }
    }

    pub(crate) fn search_query_mut(&mut self) -> Option<&mut String> {
        match self.top_mut() {
            Some(ActiveOverlay::Search { query, .. }) => Some(query),
            _ => None,
        }
    }

    pub(crate) fn has_search_origin(&self) -> bool {
        matches!(
            self.top(),
            Some(ActiveOverlay::Search {
                origin: Some(_),
                ..
            })
        )
    }

    pub(crate) fn take_search(&mut self) -> Option<(String, Option<Navigation>)> {
        if matches!(self.top(), Some(ActiveOverlay::Search { .. })) {
            match self.stack.pop() {
                Some(ActiveOverlay::Search { query, origin }) => Some((query, origin)),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }
}

/// Hardware MIDI ports, learn/record arms, live CC snapshots, tap-tempo, and feedback diff state.
pub struct MidiState {
    /// Connected MIDI input port, set by the frontend.
    pub port: Option<String>,
    /// Connected MIDI output port for LED/OLED feedback, set by the frontend.
    pub out_port: Option<String>,
    /// Discovered OS MIDI input port names (updated on startup & rescan).
    pub in_ports: Vec<String>,
    /// Discovered OS MIDI output port names (updated on startup & rescan).
    pub out_ports: Vec<String>,
    /// Custom loaded MIDI device profile (overrides built-in `config.midi_profile` when set).
    pub custom_profile: Option<cadence_core::midi_map::MidiProfile>,
    /// Armed 1-key MIDI Learn target (`M`).
    pub learn: Option<cadence_core::midi_map::MidiTarget>,
    /// Live MIDI note recording (`R`: step-entry when stopped, quantized overdub when playing).
    pub record: bool,
    pub(crate) last_rec_step: Option<u64>,
    /// Selected mapping row in the MIDI Devices tab.
    pub cursor: usize,
    /// Decoupled viewport row scroll offset on the MIDI Devices tab.
    pub scroll_offset: Option<usize>,
    /// Recent incoming MIDI activity monitor (newest first).
    pub log: VecDeque<midi::MidiLogEntry>,
    /// Live incoming CC value snapshot (`0..=127`) per CC number.
    pub cc_live: [Option<u8>; 128],
    pub(crate) pickup_latched: HashMap<u64, bool>,
    pub(crate) tap_instants: VecDeque<Instant>,
    pub(crate) feedback_cache: midi::MidiFeedbackCache,
    /// Last MIDI message received, for display.
    pub last: Option<String>,
}

impl Default for MidiState {
    fn default() -> Self {
        Self {
            port: None,
            out_port: None,
            in_ports: Vec::new(),
            out_ports: Vec::new(),
            custom_profile: None,
            learn: None,
            record: false,
            last_rec_step: None,
            cursor: 0,
            scroll_offset: None,
            log: midi::new_midi_log(),
            cc_live: [None; 128],
            pickup_latched: HashMap::new(),
            tap_instants: VecDeque::new(),
            feedback_cache: midi::MidiFeedbackCache::default(),
            last: None,
        }
    }
}

/// Cached per-bar take summary data (independent of `cursor_bar` and `mark_range`)
/// so 60 Hz Take deck projections skip `Take::clone()` and `Take::states()` replays.
#[derive(Clone, Debug)]
pub(crate) struct CachedTakeBar {
    pub take_bar: usize,
    pub song_bar: Option<usize>,
    pub in_loop: bool,
    pub overrides: Vec<(usize, String)>,
    pub edited: bool,
    pub muted_lanes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TakeSummaryCacheKey {
    pub is_active: bool,
    pub take_generation: u64,
    pub header_fingerprint: (usize, usize, usize, usize, usize),
    pub title: String,
    pub start_step: u64,
    pub total_bars: usize,
    pub steps_per_bar: u64,
    pub event_count: usize,
    pub last_event_at: Option<u64>,
    pub last_event_label: Option<String>,
    pub initial_active_len: usize,
    pub header_bpm_bits: u64,
    pub header_bars: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct TakeSummaryCache {
    pub key: TakeSummaryCacheKey,
    pub title: String,
    pub total_bars: usize,
    pub bars: Vec<CachedTakeBar>,
    pub events: Vec<crate::view::TakeEventMarker>,
}

/// Session take recording, range-marking, disk journal paths, and active growing-keeps state.
pub struct TakeSession {
    pub cursor_bar: usize,
    /// Decoupled horizontal bar-card scroll offset (`None` follows `cursor_bar`).
    pub bar_scroll_offset: Option<usize>,
    pub mark_start: Option<usize>,
    pub mark_end: Option<usize>,
    /// Active range-selection anchor bar in the Take deck (`v`).
    pub visual_anchor: Option<usize>,
    /// Explicit take recording arm flag (initialized from `config.auto_record_takes`, default `false`).
    pub armed: bool,
    pub(crate) saved: bool,
    pub(crate) active: Option<cadence_core::take::TakeJournal>,
    pub(crate) last: Option<cadence_core::take::Take>,
    pub(crate) last_sealed_path: Option<PathBuf>,
    pub(crate) session_dir: Option<PathBuf>,
    pub(crate) growing_keeps: Vec<overrides::GrowingKeep>,
    pub(crate) growing_keep_revision: Option<u64>,
    pub(crate) generation: u64,
    pub(crate) summary_cache: RefCell<Option<TakeSummaryCache>>,
}

impl TakeSession {
    pub(crate) fn new(armed: bool) -> Self {
        Self {
            cursor_bar: 0,
            bar_scroll_offset: None,
            mark_start: None,
            mark_end: None,
            visual_anchor: None,
            armed,
            saved: false,
            active: None,
            last: None,
            last_sealed_path: None,
            session_dir: None,
            growing_keeps: Vec::new(),
            growing_keep_revision: None,
            generation: 0,
            summary_cache: RefCell::new(None),
        }
    }

    pub(crate) fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.summary_cache.get_mut().take();
    }

    pub(crate) fn set_active(&mut self, journal: Option<cadence_core::take::TakeJournal>) {
        self.active = journal;
        self.bump_generation();
    }

    pub(crate) fn take_active(&mut self) -> Option<cadence_core::take::TakeJournal> {
        let out = self.active.take();
        if out.is_some() {
            self.bump_generation();
        }
        out
    }

    pub(crate) fn set_last(&mut self, take: Option<cadence_core::take::Take>) {
        self.last = take;
        self.bump_generation();
    }

    pub(crate) fn take_last(&mut self) -> Option<cadence_core::take::Take> {
        let out = self.last.take();
        if out.is_some() {
            self.bump_generation();
        }
        out
    }
}

/// Discovered sample/preset/groove catalogs, decoded sample bank, asset issues, and background sample loader.
pub struct AssetCatalogs {
    pub library: SampleLibrary,
    pub(crate) presets: PresetCatalog,
    pub(crate) filter_grooves: FilterGrooveCatalog,
    pub(crate) custom_presets: bool,
    pub(crate) samples: HashMap<cadence_core::rack::ModuleSampleKey, Arc<SampleData>>,
    pub(crate) issues: Vec<SampleIssue>,
    pub(crate) browser_loader: Option<browser::BrowserLoader>,
    pub(crate) browser_generation: u64,
}

impl AssetCatalogs {
    pub(crate) fn new(
        library: SampleLibrary,
        presets: PresetCatalog,
        filter_grooves: FilterGrooveCatalog,
    ) -> Self {
        Self {
            library,
            presets,
            filter_grooves,
            custom_presets: false,
            samples: HashMap::new(),
            issues: Vec::new(),
            browser_loader: None,
            browser_generation: 0,
        }
    }
}

/// Settings overlay cursor/editing flags and global config dirty/auto-persist state.
#[derive(Clone, Debug, Default)]
pub struct SettingsUiState {
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub(crate) editing: Option<(SettingsDirKind, String)>,
    pub(crate) editing_values: bool,
    pub config_dirty: bool,
    pub(crate) persist_on_change: bool,
}

impl SettingsUiState {
    pub(crate) fn clear_editing(&mut self) {
        self.editing = None;
        self.editing_values = false;
    }
}

/// Help modal tab/search state and shared overlay scroll cursor.
#[derive(Clone, Debug, Default)]
pub struct HelpUiState {
    pub tab: usize,
    pub query: String,
    pub searching: bool,
    /// Scroll cursor for Help / Inspect / Assets overlays (isolated from deck `control_cursor`).
    pub overlay_scroll: usize,
    /// Decoupled candidate-list scroll offset for `Create` / `Authoring` / `Workflow` sheets.
    pub draft_scroll_offset: Option<usize>,
    /// Decoupled list scroll offset for `Picker` sheets.
    pub picker_scroll_offset: Option<usize>,
}

impl HelpUiState {
    pub(crate) fn clear_search(&mut self) {
        self.searching = false;
        self.query.clear();
    }
}

/// Focused bottom-toolbar control inside the dedicated Sample / Waveform deck (`gw`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SampleToolbarField {
    #[default]
    Cursor,
    Sensitivity,
    MinGap,
    GridDivisions,
    LoopXfade,
    SnapZero,
}

impl SampleToolbarField {
    pub const ALL: [Self; 6] = [
        Self::Cursor,
        Self::Sensitivity,
        Self::MinGap,
        Self::GridDivisions,
        Self::LoopXfade,
        Self::SnapZero,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&f| f == self).unwrap_or(0)
    }

    pub fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let next = (self.index() as isize + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cursor => "CURSOR",
            Self::Sensitivity => "SENSITIVITY",
            Self::MinGap => "MIN GAP",
            Self::GridDivisions => "GRID",
            Self::LoopXfade => "LOOP XFADE",
            Self::SnapZero => "SNAP",
        }
    }
}

/// Cached waveform peak + RMS envelopes for the Sample / Waveform deck (`gw`),
/// avoiding redundant full-WAV PCM scans on 60 Hz redraws.
#[derive(Clone, Debug)]
pub(crate) struct SampleWaveformCache {
    pub target: (Id, u16, u16),
    /// Weak pointer to the decoded `SampleData` allocation so in-place offline edits
    /// (normalize/fade/reverse/trim) or reloads with identical frame counts invalidate cleanly.
    pub sample: Weak<SampleData>,
    pub total_frames: usize,
    pub view_start_frame: usize,
    pub view_end_frame: usize,
    pub detail_peaks: Arc<[(f32, f32)]>,
    pub detail_rms: Arc<[f32]>,
    pub overview_peaks: Arc<[(f32, f32)]>,
}

/// Dedicated Sample / Waveform deck (`gw`) viewport, slicing analysis parameters, and edit cursor.
#[derive(Clone, Debug)]
pub struct SampleDeckUiState {
    pub cursor_frame: usize,
    /// Horizontal waveform zoom (`1.0` = full sample, up to `128.0` = fine sample inspection).
    pub zoom: f32,
    /// Vertical waveform amplitude magnification (`0.5..=4.0`, default `1.0`).
    pub v_zoom: f32,
    /// Leftmost visible frame index for smooth horizontal scrolloff.
    pub view_start_frame: usize,
    /// True when `view_start_frame` clamps around `cursor_frame`; `false` during free viewport pan.
    pub view_follow_cursor: bool,
    /// Transient detector sensitivity (`0.05..=1.0`, higher detects softer hits).
    pub sensitivity: f32,
    /// Minimum refractory gap between transient slices in milliseconds (`10..=500`).
    pub min_gap_ms: f32,
    /// Equal-grid slice count (`2..=32`).
    pub grid_divisions: usize,
    /// Snap new/adjusted crop, loop, and slice boundaries to nearest zero-crossing.
    pub snap_zero: bool,
    /// Active bottom-toolbar control (`j`/`k` cycles).
    pub toolbar_field: SampleToolbarField,
    /// Last projected `(rack, zone, module)` target so switching targets resets zoom/cursor cleanly.
    pub last_target: Option<(Id, u16, u16)>,
    pub(crate) waveform_cache: RefCell<Option<SampleWaveformCache>>,
}

impl Default for SampleDeckUiState {
    fn default() -> Self {
        Self {
            cursor_frame: 0,
            zoom: 1.0,
            v_zoom: 1.0,
            view_start_frame: 0,
            view_follow_cursor: true,
            sensitivity: 0.55,
            min_gap_ms: 50.0,
            grid_divisions: 8,
            snap_zero: true,
            toolbar_field: SampleToolbarField::Cursor,
            last_target: None,
            waveform_cache: RefCell::new(None),
        }
    }
}

/// Sound Rack deck tab, Panel module pill cursor, Zone cursor, and 2D Patchbay selection/zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackUiState {
    pub tab: RackTab,
    pub panel_slot: usize,
    pub strip_scroll: usize,
    pub zone_cursor: usize,
    /// Multi-zone kits on `Panel`: show Zone Macro Card Grid instead of the active Zone's Macro Circuit.
    pub kit_grid: bool,
    pub patchbay_col: usize,
    pub patchbay_row: usize,
    pub patchbay_col_scroll: Option<usize>,
    pub patchbay_row_scroll: Option<usize>,
    pub patchbay_cable_id: Option<u16>,
    pub patchbay_zoom: f32,
    pub patchbay_v_zoom: f32,
}

impl Default for RackUiState {
    fn default() -> Self {
        Self {
            tab: RackTab::default(),
            panel_slot: 0,
            strip_scroll: 0,
            zone_cursor: 0,
            kit_grid: false,
            patchbay_col: 0,
            patchbay_row: 0,
            patchbay_col_scroll: None,
            patchbay_row_scroll: None,
            patchbay_cable_id: None,
            patchbay_zoom: 1.0,
            patchbay_v_zoom: 1.0,
        }
    }
}

/// Revision-keyed memoization cache for 16-bin Arrange placement micro-density envelopes.
#[derive(Default)]
pub(crate) struct PlacementDensityCache {
    pub revision: Option<u64>,
    pub entries: HashMap<(Id, u32), crate::view::PlacementDensityBins>,
}

/// Arrange deck mode, paging/zoom, playhead/event selection, pitch-bank anchor, and inspection cache.
pub struct ArrangeUiState {
    pub view: ArrangeView,
    /// Optional explicit page stride override; when `None`, paging uses `arrange_page_steps()`.
    pub page_steps: Option<usize>,
    /// Horizontal zoom factor for Arrange (`1.0` = `song_bars.min(16)` bars, down to `0.125` for 128 bars).
    pub zoom: f32,
    /// Vertical lane row-height zoom for Arrange (`0.5..=2.5`, default `1.0`).
    pub v_zoom: f32,
    pub step: u32,
    /// Bar/step-aligned horizontal viewport anchor used for smooth scrolloff in Arrange.
    pub viewport_start_step: usize,
    /// True when horizontal viewport follows `step`; `false` during free wheel/trackpad pan.
    pub viewport_follow_cursor: bool,
    /// Top visible lane row index for decoupled vertical Arrange scrolling.
    pub lane_scroll: usize,
    /// True when vertical Arrange window centers on `selected_lane`; `false` during free wheel pan.
    pub lane_follow_cursor: bool,
    pub event: Option<EventKey>,
    /// Parked pitch-bank anchor; observed transport never changes it.
    pub pitch_anchor: Option<u8>,
    pub(crate) pitch_lane: Option<Id>,
    pub(crate) source_cursor: usize,
    /// Decoupled scroll offset inside `ArrangementInspect` (`EventInspection`).
    pub inspect_scroll_offset: Option<usize>,
    /// Shared Voice Racks whose multiple Arrange lanes are currently folded into one row.
    pub folded_racks: BTreeSet<Id>,
    pub(crate) inspection_cache: RefCell<Option<arrangement::CachedArrangementInspection>>,
    pub(crate) density_cache: RefCell<PlacementDensityCache>,
}

impl ArrangeUiState {
    pub(crate) fn new(selected_lane: Option<Id>) -> Self {
        Self {
            view: ArrangeView::Placements,
            page_steps: None,
            zoom: 1.0,
            v_zoom: 1.0,
            step: 0,
            viewport_start_step: 0,
            viewport_follow_cursor: true,
            lane_scroll: 0,
            lane_follow_cursor: true,
            event: None,
            pitch_anchor: None,
            pitch_lane: selected_lane,
            source_cursor: 0,
            inspect_scroll_offset: None,
            folded_racks: BTreeSet::new(),
            inspection_cache: RefCell::new(None),
            density_cache: RefCell::new(PlacementDensityCache::default()),
        }
    }
}

/// Persistent `Phrase Bloom` Compose Halo & Piano Roll state on Pattern `Notes`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternComposeState {
    /// True when the persistent `Phrase Bloom` 9-petal Compose Halo is active (`e` on Pattern `Notes`),
    /// staying live across note clicks, velocity-stem drags, and lane/material switches until `Esc`.
    pub active: bool,
    /// Base duration in `960 PPQ` rational ticks (`240` = 1/16, `480` = 1/8, `320` = 1/12T, `960` = 1/4).
    pub base_dur_ticks: u32,
    /// Dotted duration multiplier (`× 3 / 2`).
    pub dotted: bool,
    /// Active floating `/` Tuplet Subdivision Prompt (`2..=5`).
    pub tuplet_split_prompt: bool,
    /// Render pitched ghost capsules from concurrent sibling lanes behind foreground notes.
    pub ghosts_visible: bool,
    /// Remembered MIDI pitch anchor (`0..=127`) when chaining across rests or empty steps.
    pub cursor_midi: u8,
    /// Fractional sub-step tick offset (`0..240`) anchored to `sub_tick_anchor`.
    pub sub_tick_offset: u32,
    /// `(selected_node, cursor_step)` for which `sub_tick_offset` is valid.
    pub sub_tick_anchor: Option<(Option<Id>, usize)>,
}

impl Default for PatternComposeState {
    fn default() -> Self {
        Self {
            active: false,
            base_dur_ticks: cadence_core::music::TICKS_PER_STEP,
            dotted: false,
            tuplet_split_prompt: false,
            ghosts_visible: true,
            cursor_midi: 60,
            sub_tick_offset: 0,
            sub_tick_anchor: None,
        }
    }
}

impl PatternComposeState {
    #[inline]
    pub fn effective_dur_ticks(&self) -> u32 {
        if self.dotted {
            (self.base_dur_ticks.saturating_mul(3)) / 2
        } else {
            self.base_dur_ticks
        }
    }

    #[inline]
    pub fn sub_ticks_for(&self, node: Option<Id>, step: usize) -> u32 {
        if self.sub_tick_anchor == Some((node, step)) {
            self.sub_tick_offset
                .min(cadence_core::music::TICKS_PER_STEP - 1)
        } else {
            0
        }
    }

    #[inline]
    pub fn set_sub_ticks(&mut self, node: Option<Id>, step: usize, sub_ticks: u32) {
        if sub_ticks == 0 {
            self.sub_tick_offset = 0;
            self.sub_tick_anchor = None;
        } else {
            self.sub_tick_offset = sub_ticks.min(cadence_core::music::TICKS_PER_STEP - 1);
            self.sub_tick_anchor = Some((node, step));
        }
    }
}

/// Deck-level view/cursor/zoom parameters and workspace chrome visibility flags.
#[derive(Clone, Debug)]
pub struct ViewState {
    /// Horizontal zoom factor for Pattern (`1.0` = `length.clamp(1, 16)` steps, bounded by `4..=64` steps).
    pub pattern_zoom: f32,
    /// Vertical pitch/row zoom factor for Pattern (`0.5..=2.5`, default `1.0`).
    pub pattern_v_zoom: f32,
    /// Vertical pitch-row scroll offset applied when Pattern Piano Roll pans vertically.
    pub pattern_pitch_scroll: isize,
    /// Locked vertical pitch range `(node_id, scope, lo, hi)` captured during pointer note edits
    /// so consecutive placements never auto-recenter or shift rows under the pointer.
    pub pattern_pitch_range_lock: Option<(Id, crate::EditScope, u8, u8)>,
    /// Leftmost visible step index when Pattern is panned horizontally via wheel/trackpad.
    pub pattern_step_scroll: usize,
    /// True when Pattern horizontal window follows `cursor`; `false` during free wheel pan.
    pub pattern_follow_cursor: bool,
    /// Persistent `Phrase Bloom` Compose Halo & Piano Roll visual state on Pattern `Notes`.
    pub pattern_compose: PatternComposeState,
    /// Horizontal node-column scale factor for Signal and Composition Graphs (`0.65..=1.75`, default `1.0`).
    pub graph_zoom: f32,
    /// Vertical node-row scale factor for Signal and Composition Graphs (`0.65..=1.75`, default `1.0`).
    pub graph_v_zoom: f32,
    /// Decoupled column viewport scroll offset for Signal / Composition Graphs.
    pub graph_col_scroll: Option<usize>,
    /// Decoupled row viewport scroll offset for Signal / Composition Graphs.
    pub graph_row_scroll: Option<usize>,
    /// Focused vertical row inside the selected Mixer channel strip (`Fader → Pan → Inserts → Sends → Output → Ducks`).
    pub mixer_slot: MixerSlot,
    /// Number of scrollable bank channel strips visible in the current Mixer viewport, supplied by the frontend.
    pub mixer_page_size: usize,
    /// Number of visible detail rows in the Mixer's fixed-height inspector stack, supplied by the frontend.
    pub mixer_detail_rows: usize,
    /// Leftmost visible bank rack strip index for smooth horizontal Mixer scrolling.
    pub mixer_scroll: usize,
    /// True when `mixer_scroll` clamps around `selected_rack`; `false` during free horizontal pan.
    pub mixer_bank_follow_selection: bool,
    /// Top visible detail row index for smooth vertical scrolling inside the Mixer detail stack.
    pub mixer_detail_scroll: usize,
    /// True when `mixer_detail_scroll` clamps around `mixer_slot`; `false` during free vertical chip pan.
    pub mixer_detail_follow_selection: bool,
    /// Decoupled vertical chip-box scroll `(rack, top_row)` when hovering any overflowing strip.
    pub mixer_hovered_chip_scroll: Option<(RackRef, usize)>,
    /// Last rack whose Mixer detail stack was synced, so switching racks resets detail scroll cleanly.
    pub mixer_detail_rack: Option<RackRef>,
    /// Remembers whether the last direct Bank focus/search targeted Material (`true`) vs Launch (`false`)
    /// solely as a fallback when no pointer cursor hovers a specific Bank sub-pane.
    pub bank_material_active: bool,
    pub bank_lane_idx: usize,
    pub bank_launch_idx: usize,
    /// Top visible row index in `BANK · SECTIONS` when sections overflow multiple rows.
    pub bank_section_scroll: usize,
    pub bank_section_follow_active: bool,
    /// Leftmost visible part card offset in `BANK · LAUNCH` during horizontal pan.
    pub bank_part_scroll: usize,
    pub bank_part_follow_selection: bool,
    /// Stable top visible row index in `BANK · MATERIAL` (never recentered on mouse click).
    pub bank_material_scroll: usize,
    /// True when keyboard cursor movement should edge-scroll `bank_material_scroll` to keep selection visible.
    pub bank_material_follow_selection: bool,
    /// Stable top visible lane row index in `BANK · LAUNCH` (never recentered on mouse click).
    pub bank_lane_scroll: usize,
    /// True when keyboard cursor movement should edge-scroll `bank_lane_scroll` to keep selection visible.
    pub bank_lane_follow_selection: bool,
    /// Visible row capacities reported by the active Bank pane geometry for jump-free wheel clamping.
    pub bank_lane_rows: Option<usize>,
    pub bank_material_rows: Option<usize>,
    /// Which graph the Graph deck shows; `V` switches.
    pub graph_mode: crate::GraphMode,
    /// Selected column (`0..5`) and row in the Signal Graph.
    pub graph_col: usize,
    pub graph_row: usize,
    /// Selected column and row in the Composition Graph.
    pub composition_col: usize,
    pub composition_row: usize,
    /// Selected macro slot (`0..8`) in the Project Macros Deck.
    pub macro_cursor: usize,
    /// Focused binding row inside the selected macro (`None` = Macro Dial, `Some(i)` = Binding row `i`).
    pub macro_binding_cursor: Option<usize>,
    /// Decoupled horizontal Macro strip scroll offset (`None` follows `macro_cursor`).
    pub macro_strip_scroll: Option<usize>,
    /// Decoupled vertical Macro bindings list scroll offset (`None` follows `macro_binding_cursor`).
    pub macro_binding_scroll: Option<usize>,
    /// Stage lens (`Conductor Orbit` vs. `Linear Roll`) on `Detail::Section` and `Detail::Placement`.
    pub object_stage_mode: crate::ObjectStageMode,
    /// Live pointer hover context synced from the GUI so single-key left-hand verbs target what the cursor points at.
    pub hovered: Option<crate::pointer::HoveredContext>,
    /// Suppresses stale cross-deck pointer hover after an explicit deck/pane focus switch (`1..5`, `Tab`, `G` Pie)
    /// until the mouse cursor physically moves again (`PointerEvent::Move`) or clicks.
    pub hover_suppressed_until_move: bool,
    /// Multi-item marquee / box selection state on the Pattern deck.
    pub pattern_selection: crate::selection::PatternSelection,
    /// Multi-placement / cell box selection state on the Arrange deck.
    pub arrange_selection: crate::selection::ArrangeSelection,
    /// Per-Rack active inline stereo-chain stage focus (`Overview`, `Effect`, `Modulator`, or `Out`).
    pub rack_chain_focus: HashMap<RackRef, crate::rack::RackChainFocus>,
    pub tips: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            pattern_zoom: 1.0,
            pattern_v_zoom: 1.0,
            pattern_pitch_scroll: 0,
            pattern_pitch_range_lock: None,
            pattern_step_scroll: 0,
            pattern_follow_cursor: true,
            pattern_compose: PatternComposeState::default(),
            graph_zoom: 1.0,
            graph_v_zoom: 1.0,
            graph_col_scroll: None,
            graph_row_scroll: None,
            mixer_slot: MixerSlot::Fader,
            mixer_page_size: 4,
            mixer_detail_rows: 3,
            mixer_scroll: 0,
            mixer_bank_follow_selection: true,
            mixer_detail_scroll: 0,
            mixer_detail_follow_selection: true,
            mixer_hovered_chip_scroll: None,
            mixer_detail_rack: None,
            bank_material_active: false,
            bank_lane_idx: 0,
            bank_launch_idx: 0,
            bank_section_scroll: 0,
            bank_section_follow_active: true,
            bank_part_scroll: 0,
            bank_part_follow_selection: true,
            bank_material_scroll: 0,
            bank_material_follow_selection: true,
            bank_lane_scroll: 0,
            bank_lane_follow_selection: true,
            bank_lane_rows: None,
            bank_material_rows: None,
            graph_mode: crate::GraphMode::Signal,
            graph_col: 0,
            graph_row: 0,
            composition_col: 0,
            composition_row: 0,
            macro_cursor: 0,
            macro_binding_cursor: None,
            macro_strip_scroll: None,
            macro_binding_scroll: None,
            object_stage_mode: crate::ObjectStageMode::Orbit,
            hovered: None,
            hover_suppressed_until_move: false,
            pattern_selection: crate::selection::PatternSelection::default(),
            arrange_selection: crate::selection::ArrangeSelection::default(),
            rack_chain_focus: HashMap::new(),
            tips: true,
        }
    }
}
