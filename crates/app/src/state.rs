//! Cohesive state sub-structs, workspace modality, and unified [`OverlayStack`] owned by [`App`].
mod assets;
pub use assets::AssetCatalogs;
mod help;
mod settings;
pub(crate) use help::HelpAction;
pub use help::HelpUiState;
pub use settings::SettingsUiState;
pub(crate) use settings::{SettingsAction, SettingsCoreRow, SettingsDirKind, SettingsRowTarget};

use crate::{
    arrangement, browser, file_hub, groove_browser, midi, overrides, palette, picker,
    preset_browser, radial, song_props, value_editor, ArrangeView, ConfirmAction, MixerSlot,
    Navigation, PropertySheet, RackTab, WorkflowDraft,
};
use cadence_core::arrangement_view::EventKey;
use cadence_core::material::Id;
use cadence_core::mixer::RackRef;
use cadence_core::sampler::SampleData;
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

pub(crate) fn scaled_zoom(current: f32, factor: f32, min: f32, max: f32) -> f32 {
    let current = sanitize_zoom(current, min, max);
    if !factor.is_finite() || factor <= 0.0 {
        return current;
    }
    let value = (current * factor).clamp(min, max);
    if (value - 1.0).abs() < 0.01 {
        1.0
    } else {
        value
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

/// Read-only information surfaces share cursor and dismissal behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayCard {
    Help,
    Inspect,
    Assets,
}

/// Single authoritative overlay / modal / radial frame pushed onto [`OverlayStack`].
pub(crate) enum ActiveOverlay {
    Confirm(ConfirmAction),
    ValueInput(Box<value_editor::ValueInput>),
    Radial(Box<radial::RadialMenuState>),
    Picker(Box<picker::Picker>),
    Properties(PropertySheet),
    Browser(Box<browser::BrowserState>),
    PresetBrowser(Box<preset_browser::PresetBrowserState>),
    GrooveBrowser(Box<groove_browser::GrooveBrowserState>),
    SongProperties(song_props::SongPropertiesState),
    Palette(Box<palette::PaletteState>),
    FileHub(Box<file_hub::FileHubState>),
    Search {
        query: crate::input::MaterialQuery,
        origin: Navigation,
    },
    ArrangementInspect,
    Card {
        kind: OverlayCard,
        scroll: usize,
    },
    Settings,
}

impl ActiveOverlay {
    fn has_project_preview(&self) -> bool {
        matches!(self, Self::PresetBrowser(_) | Self::GrooveBrowser(_))
    }
}

/// Hierarchical stack of open overlays (`Radial -> ValueInput`, `Workflow -> Browser`,
/// `SongProperties -> Picker`, `FileHub -> Confirm`, `Tutorial -> Palette -> Inspect`, etc.).
#[derive(Default)]
pub(crate) struct OverlayStack {
    stack: Vec<ActiveOverlay>,
    pending_confirm: Option<ConfirmAction>,
    pub(crate) settings: SettingsUiState,
    pub(crate) help: HelpUiState,
}

/// Modal handlers may only borrow or consume their own topmost frame.
/// Suspended sheets stay on the stack when a different handler is queried.
macro_rules! boxed_overlay {
    ($variant:ident, $state:ty, $get:ident, $get_mut:ident, $take:ident) => {
        pub(crate) fn $get(&self) -> Option<&$state> {
            match self.top()? {
                ActiveOverlay::$variant(value) => Some(value),
                _ => None,
            }
        }

        pub(crate) fn $get_mut(&mut self) -> Option<&mut $state> {
            match self.top_mut()? {
                ActiveOverlay::$variant(value) => Some(value),
                _ => None,
            }
        }

        pub(crate) fn $take(&mut self) -> Option<Box<$state>> {
            match self
                .stack
                .pop_if(|top| matches!(top, ActiveOverlay::$variant(_)))?
            {
                ActiveOverlay::$variant(value) => Some(value),
                _ => None,
            }
        }
    };
}

impl OverlayStack {
    boxed_overlay!(Picker, picker::Picker, picker, picker_mut, take_picker);
    boxed_overlay!(
        Browser,
        browser::BrowserState,
        browser,
        browser_mut,
        take_browser
    );
    boxed_overlay!(
        FileHub,
        file_hub::FileHubState,
        file_hub,
        file_hub_mut,
        take_file_hub
    );
    boxed_overlay!(
        ValueInput,
        value_editor::ValueInput,
        value_input,
        value_input_mut,
        take_value_input
    );
    boxed_overlay!(
        PresetBrowser,
        preset_browser::PresetBrowserState,
        preset_browser,
        preset_browser_mut,
        take_preset_browser
    );
    boxed_overlay!(
        GrooveBrowser,
        groove_browser::GrooveBrowserState,
        groove_browser,
        groove_browser_mut,
        take_groove_browser
    );
    boxed_overlay!(
        Palette,
        palette::PaletteState,
        palette,
        palette_mut,
        take_palette
    );

    pub(crate) fn card_scroll(&self) -> Option<usize> {
        match self.top()? {
            ActiveOverlay::Card { scroll, .. } => Some(*scroll),
            _ => None,
        }
    }

    pub(crate) fn scroll_card_to(&mut self, row: usize) {
        if let Some(ActiveOverlay::Card { scroll, .. }) = self.top_mut() {
            *scroll = row;
        }
    }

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
        self.clear_pending_confirm();
        self.settings.clear_editing();
        self.help.clear_search();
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
        if self.workflow().is_some() {
            self.stack.push(ActiveOverlay::Browser(state));
        } else {
            self.open_sheet(ActiveOverlay::Browser(state));
        }
    }

    pub(crate) fn open_palette(&mut self, state: Box<palette::PaletteState>) {
        self.open_sheet(ActiveOverlay::Palette(state));
    }

    /// Retain any live project preview as a parent frame. Replacing its UI
    /// without restoring its project would silently accept a temporary patch.
    pub(crate) fn clear_sheets(&mut self) {
        self.stack.retain(ActiveOverlay::has_project_preview);
    }

    pub(crate) fn open_sheet(&mut self, sheet: ActiveOverlay) {
        self.clear_sheets();
        self.stack.push(sheet);
    }

    pub(crate) fn is_preview_browser(&self) -> bool {
        self.stack.iter().any(ActiveOverlay::has_project_preview)
    }

    pub(crate) fn take_preview(&mut self) -> Option<ActiveOverlay> {
        let index = self
            .stack
            .iter()
            .rposition(ActiveOverlay::has_project_preview)?;
        Some(self.stack.remove(index))
    }

    /// The committed document and sample paths remain the persistence source
    /// while auditioning a replacement, even under a nested overlay.
    pub(crate) fn preview_document(
        &self,
        doc: &crate::Document,
    ) -> Option<&crate::preview_browser::PreviewDocument> {
        self.stack.iter().rev().find_map(|overlay| match overlay {
            ActiveOverlay::PresetBrowser(pb) => {
                Some(&pb.session.checked_original(doc).ok()?.document)
            }
            ActiveOverlay::GrooveBrowser(gb) => {
                Some(&gb.session.checked_original(doc).ok()?.document)
            }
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

    pub(crate) fn properties(&self) -> Option<&PropertySheet> {
        match self.top() {
            Some(ActiveOverlay::Properties(sheet)) => Some(sheet),
            _ => None,
        }
    }

    pub(crate) fn properties_mut(&mut self) -> Option<&mut PropertySheet> {
        match self.top_mut() {
            Some(ActiveOverlay::Properties(sheet)) => Some(sheet),
            _ => None,
        }
    }

    pub(crate) fn workflow(&self) -> Option<&WorkflowDraft> {
        self.properties()?.workflow()
    }

    pub(crate) fn workflow_mut(&mut self) -> Option<&mut WorkflowDraft> {
        self.properties_mut()?.workflow_mut()
    }

    pub(crate) fn take_top_origin(&mut self) -> Option<Navigation> {
        match self.top_mut() {
            Some(ActiveOverlay::Properties(sheet)) => sheet.origin.take(),
            _ => None,
        }
    }

    /// Inspect a suspended `Workflow` directly underneath an open `Browser`, if any.
    pub(crate) fn browser_return_workflow(&self) -> Option<&WorkflowDraft> {
        match self.stack.as_slice() {
            [.., ActiveOverlay::Properties(sheet), ActiveOverlay::Browser(_)] => sheet.workflow(),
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

    pub(crate) fn search_query(&self) -> Option<&crate::input::MaterialQuery> {
        match self.top()? {
            ActiveOverlay::Search { query, .. } => Some(query),
            _ => None,
        }
    }

    pub(crate) fn take_search(&mut self) -> Option<(crate::input::MaterialQuery, Navigation)> {
        match self
            .stack
            .pop_if(|top| matches!(top, ActiveOverlay::Search { .. }))?
        {
            ActiveOverlay::Search { query, origin } => Some((query, origin)),
            _ => None,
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
    /// The first bar of a Shift-selection stays fixed when the cursor crosses it.
    pub visual_anchor: Option<usize>,
    /// Explicit take recording arm flag (initialized from `config.auto_record_takes`, default `false`).
    pub armed: bool,
    pub(crate) saved: bool,
    pub(crate) active: Option<cadence_core::take::TakeJournal>,
    pub(crate) last: Option<cadence_core::take::Take>,
    pub(crate) last_sealed_path: Option<PathBuf>,
    pub(crate) session_dir: Option<PathBuf>,
    pub(crate) growing_keeps: overrides::GrowingKeeps,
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
            growing_keeps: Default::default(),
            generation: 0,
            summary_cache: RefCell::new(None),
        }
    }

    pub(crate) fn clear_marks(&mut self) {
        self.visual_anchor = None;
        self.mark_start = None;
        self.mark_end = None;
    }

    pub(crate) fn move_cursor(&mut self, bar: usize) {
        self.cursor_bar = bar;
        if let Some(anchor) = self.visual_anchor {
            self.mark_start = Some(anchor.min(bar));
            self.mark_end = Some(anchor.max(bar));
        }
    }

    pub(crate) fn select_bar(&mut self, bar: usize, extend: bool, total: usize) {
        let Some(last) = total.checked_sub(1) else {
            return;
        };
        if extend {
            let anchor = self
                .visual_anchor
                .or(self.mark_start)
                .unwrap_or(self.cursor_bar);
            self.visual_anchor = Some(anchor.min(last));
        } else {
            self.clear_marks();
        }
        self.move_cursor(bar.min(last));
    }

    pub(crate) fn select_range(
        &mut self,
        start: usize,
        end: usize,
        total: usize,
    ) -> Option<(usize, usize)> {
        let last = total.checked_sub(1)?;
        let first = start.min(end).min(last);
        let last = start.max(end).min(last);
        self.visual_anchor = None;
        self.mark_start = Some(first);
        self.mark_end = Some(last);
        self.cursor_bar = last;
        Some((first, last))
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
#[derive(Clone, Debug, PartialEq)]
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
    /// Transient detector sensitivity (`0.0..=1.0`, higher detects softer hits).
    pub sensitivity: f32,
    /// Refractory gap in milliseconds, bounded by the transient detector.
    pub min_gap_ms: f32,
    /// Equal-grid slice count (`2..=32`).
    pub grid_divisions: usize,
    /// Snap new/adjusted crop, loop, and slice boundaries to nearest zero-crossing.
    pub snap_zero: bool,
    /// Active bottom-toolbar control (`j`/`k` cycles).
    pub toolbar_field: SampleToolbarField,
    /// Last projected `(rack, zone, module)` target so switching targets resets zoom/cursor cleanly.
    pub last_target: Option<(Id, u16, u16)>,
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
        }
    }
}

/// Sound Rack deck tab, Panel module pill cursor, Zone cursor, and 2D Patchbay selection/zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackUiState {
    chain_focus: crate::RackChainFocus,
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

impl RackUiState {
    pub(crate) fn chain_focus(&self) -> crate::RackChainFocus {
        self.chain_focus
    }

    pub(crate) fn select_tab(&mut self, tab: RackTab) {
        self.tab = tab;
        self.chain_focus = crate::RackChainFocus::Overview;
    }

    pub(crate) fn select_panel_slot(&mut self, slot: usize) {
        self.panel_slot = slot;
        self.kit_grid = false;
        self.chain_focus = crate::RackChainFocus::Overview;
    }

    pub(crate) fn select_chain_stage(
        &mut self,
        rack: &cadence_core::mixer::Rack,
        stage: crate::RackChainFocus,
    ) -> bool {
        if !stage.belongs_to(rack) {
            return false;
        }
        self.chain_focus = stage;
        true
    }

    pub(crate) fn repair_chain_stage(&mut self, rack: &cadence_core::mixer::Rack) -> bool {
        if self.chain_focus.belongs_to(rack) {
            return false;
        }
        self.chain_focus = crate::RackChainFocus::Overview;
        true
    }

    pub(crate) fn reset_for_retarget(&mut self) {
        self.chain_focus = crate::RackChainFocus::Overview;
        self.panel_slot = 0;
        self.strip_scroll = 0;
        self.zone_cursor = 0;
        self.patchbay_cable_id = None;
        self.patchbay_col_scroll = None;
        self.patchbay_row_scroll = None;
    }
}

impl Default for RackUiState {
    fn default() -> Self {
        Self {
            chain_focus: crate::RackChainFocus::Overview,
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
    pub step: u32,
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
            step: 0,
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
    /// True when the persistent `Phrase Bloom` 10-petal Compose Halo is active on Pattern `Notes`,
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
    /// Locked vertical pitch range `(node_id, scope, lo, hi)` captured during pointer note edits
    /// so consecutive placements never auto-recenter or shift rows under the pointer.
    pub pattern_pitch_range_lock: Option<(Id, crate::EditScope, u8, u8)>,
    /// Persistent `Phrase Bloom` Compose Halo & Piano Roll visual state on Pattern `Notes`.
    pub pattern_compose: PatternComposeState,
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
    /// Selected macro slot (`0..8`) in the Project Macros Deck.
    pub macro_cursor: usize,
    /// Focused binding row inside the selected macro (`None` = Macro Dial, `Some(i)` = Binding row `i`).
    pub macro_binding_cursor: Option<usize>,
    /// Decoupled horizontal Macro strip scroll offset (`None` follows `macro_cursor`).
    pub macro_strip_scroll: Option<usize>,
    /// Decoupled vertical Macro bindings list scroll offset (`None` follows `macro_binding_cursor`).
    pub macro_binding_scroll: Option<usize>,
    /// Live pointer hover context synced from the GUI so single-key left-hand verbs target what the cursor points at.
    pub hovered: Option<crate::pointer::HoveredContext>,
    /// Suppresses stale cross-deck pointer hover after an explicit deck/pane focus switch (`1..5`, `Tab`, `G` Pie)
    /// until the mouse cursor physically moves again (`PointerEvent::Move`) or clicks.
    pub hover_suppressed_until_move: bool,
    /// Multi-placement / cell box selection state on the Arrange deck.
    pub arrange_selection: crate::selection::ArrangeSelection,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            pattern_pitch_range_lock: None,
            pattern_compose: PatternComposeState::default(),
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
            macro_cursor: 0,
            macro_binding_cursor: None,
            macro_strip_scroll: None,
            macro_binding_scroll: None,
            hovered: None,
            hover_suppressed_until_move: false,
            arrange_selection: crate::selection::ArrangeSelection::default(),
        }
    }
}
