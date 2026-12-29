//! Cohesive state sub-structs, workspace modality, and unified [`OverlayStack`] owned by [`App`].
mod assets;
pub use assets::AssetCatalogs;
pub(crate) use assets::{CatalogRefresh, PresetNote, SampleIntent, SampleRequest, ZoneSamples};
mod overlay_identity;
use crate::generation::Generation;
pub use overlay_identity::OverlayStamp;
mod help;
mod settings;
pub(crate) use help::HelpAction;
pub use help::HelpUiState;
pub use settings::SettingsUiState;
pub(crate) use settings::{SettingsAction, SettingsCoreRow, SettingsDirKind, SettingsRowTarget};

use crate::{
    browser, file_hub, groove_browser, overrides, palette, picker, preset_browser, radial,
    song_props, value_editor, ConfirmAction, Navigation, PropertySheet, WorkflowDraft,
};
use std::cell::RefCell;
use std::path::PathBuf;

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

pub(crate) enum CardMove {
    By(isize),
    To(usize),
    Top,
    Bottom,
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
    rows: Generation,
    keyboard_session: Generation,
    settings: SettingsUiState,
    help: HelpUiState,
    inspection: crate::view::InspectionViewport,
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
            if !matches!(self.top(), Some(ActiveOverlay::$variant(_))) {
                return None;
            }
            match self.top_mut()? {
                ActiveOverlay::$variant(value) => Some(value),
                _ => None,
            }
        }

        pub(crate) fn $take(&mut self) -> Option<Box<$state>> {
            match self.pop_if(|top| matches!(top, ActiveOverlay::$variant(_)))? {
                ActiveOverlay::$variant(value) => Some(value),
                _ => None,
            }
        }
    };
}

/// An overlay can finish locally or require a coordinated session operation.
pub(crate) enum Dismissal {
    Done,
    CancelPreview,
    CloseBrowser,
    RestoreWorkflow,
    RestoreSearch,
    StopAudition,
    RestorePrompt,
    ReleaseNotes,
}

impl OverlayStack {
    pub(crate) fn dismiss(&mut self) -> Dismissal {
        use ActiveOverlay::*;
        match self.top() {
            None => return Dismissal::Done,
            Some(PresetBrowser(_) | GrooveBrowser(_)) => return Dismissal::CancelPreview,
            Some(Browser(_)) => return Dismissal::CloseBrowser,
            Some(Properties(_)) => return Dismissal::RestoreWorkflow,
            Some(Search { .. }) => return Dismissal::RestoreSearch,
            Some(Picker(_)) => {
                self.take_picker();
                return Dismissal::StopAudition;
            }
            Some(Radial(_)) => {
                self.close_radial();
                return Dismissal::RestorePrompt;
            }
            Some(Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                self.help.clear_search();
            }
            Some(Settings) => {
                self.settings.clear_editing();
            }
            Some(Confirm(_) | ArrangementInspect) => {
                self.pop();
                return Dismissal::ReleaseNotes;
            }
            Some(FileHub(_) | Card { .. } | SongProperties(_) | Palette(_) | ValueInput(_)) => {}
        }
        self.pop();
        Dismissal::Done
    }

    pub(crate) fn follow_cursor(&mut self) {
        match self.top_mut() {
            Some(ActiveOverlay::Settings) => self.settings.follow_cursor(),
            Some(ActiveOverlay::SongProperties(sheet)) => sheet.scroll_offset = None,
            Some(ActiveOverlay::FileHub(hub)) => hub.scroll_offset = None,
            Some(ActiveOverlay::Palette(palette)) => palette.list.scroll_offset = None,
            _ => {}
        }
    }

    pub(crate) fn edit_search(&mut self, key: crate::KeyEvent) -> crate::input::SearchInput {
        match self.top_mut() {
            Some(ActiveOverlay::Search { query, .. }) => query.edit(key),
            _ => crate::input::SearchInput::Ignore,
        }
    }

    pub(crate) fn close_properties(&mut self) {
        self.pop_if(|sheet| matches!(sheet, ActiveOverlay::Properties(_)));
    }

    pub(crate) fn close_song_properties(&mut self) {
        self.pop_if(|sheet| matches!(sheet, ActiveOverlay::SongProperties(_)));
    }

    pub(crate) fn close_inspection(&mut self) {
        self.pop_if(|sheet| matches!(sheet, ActiveOverlay::ArrangementInspect));
    }

    pub(crate) fn help(&self) -> &HelpUiState {
        &self.help
    }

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

    pub(crate) fn inspection_viewport(&self) -> crate::view::InspectionViewport {
        self.inspection
    }

    pub(crate) fn set_inspection_viewport(
        &mut self,
        viewport: crate::view::InspectionViewport,
        lines: &[String],
    ) {
        if let Some(ActiveOverlay::Card {
            kind: OverlayCard::Inspect | OverlayCard::Assets,
            scroll,
        }) = self.top()
        {
            self.scroll_card_to(viewport.reflow(lines, self.inspection, *scroll));
        }
        self.inspection = viewport;
    }

    pub(crate) fn move_card(&mut self, motion: CardMove, last: usize) {
        if let Some(scroll) = self.card_scroll() {
            self.scroll_card_to(match motion {
                CardMove::By(delta) => scroll.min(last).saturating_add_signed(delta).min(last),
                CardMove::To(row) if row <= last => row,
                CardMove::To(_) => return,
                CardMove::Top => 0,
                CardMove::Bottom => last,
            });
        }
    }

    pub(crate) fn card_scroll(&self) -> Option<usize> {
        match self.top()? {
            ActiveOverlay::Card { scroll, .. } => Some(*scroll),
            _ => None,
        }
    }

    fn scroll_card_to(&mut self, row: usize) {
        if let Some(ActiveOverlay::Card { scroll, .. }) = self.top_mut() {
            *scroll = row;
        }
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
    fn top_mut(&mut self) -> Option<&mut ActiveOverlay> {
        self.rows.invalidate();
        self.stack.last_mut()
    }

    #[inline]
    fn push(&mut self, overlay: ActiveOverlay) {
        self.rows.invalidate();
        self.stack.push(overlay);
    }

    fn pop(&mut self) -> Option<ActiveOverlay> {
        self.rows.invalidate();
        self.stack.pop()
    }

    fn pop_if(&mut self, predicate: impl FnOnce(&ActiveOverlay) -> bool) -> Option<ActiveOverlay> {
        if predicate(self.top()?) {
            self.pop()
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.rows.invalidate();
        self.stack.clear();
        self.settings.clear_editing();
        self.help.clear_search();
    }

    fn pop_transient_menus(&mut self) {
        while matches!(
            self.top(),
            Some(ActiveOverlay::Radial(_) | ActiveOverlay::Palette(_))
        ) {
            self.pop();
        }
    }

    /// Push a confirmation dialog on top of any active sheet (replacing an existing top `Confirm`).
    pub(crate) fn open_confirm(&mut self, action: ConfirmAction) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.pop();
        }
        if let Some(ActiveOverlay::Confirm(cur)) = self.top_mut() {
            *cur = action;
        } else {
            self.push(ActiveOverlay::Confirm(action));
        }
    }

    /// Push an exact `ValueInput` prompt on top of the active stack (preserving an open
    /// `Radial`, `SongProperties`, or `Settings` sheet directly underneath!).
    pub(crate) fn open_value_input(&mut self, state: Box<value_editor::ValueInput>) {
        if let Some(ActiveOverlay::ValueInput(cur)) = self.top_mut() {
            *cur = state;
        } else {
            self.push(ActiveOverlay::ValueInput(state));
        }
    }

    /// Open or re-anchor a Capsule Radial (`;`, `Right-Click`, `g`, `t`, `z`, `v`, `Stage`, `Interpolation`).
    pub(crate) fn open_radial(&mut self, radial_overlay: radial::RadialMenuState) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.pop();
        }
        self.push(ActiveOverlay::Radial(Box::new(radial_overlay)));
    }

    pub(crate) fn close_radial(&mut self) {
        if matches!(self.top(), Some(ActiveOverlay::Radial(_))) {
            self.pop();
        }
    }

    /// Open a `Picker` on top of any non-transient sheet (preserving `SongProperties` / `Tutorial` underneath).
    pub(crate) fn open_picker(&mut self, p: Box<picker::Picker>) {
        self.pop_transient_menus();
        if let Some(ActiveOverlay::Picker(cur)) = self.top_mut() {
            *cur = p;
        } else {
            self.push(ActiveOverlay::Picker(p));
        }
    }

    /// Open the Sample Browser, nesting cleanly above `Workflow` when present.
    pub(crate) fn open_browser(&mut self, state: Box<browser::BrowserState>) {
        self.pop_transient_menus();
        if self.workflow().is_some() {
            self.push(ActiveOverlay::Browser(state));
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
        self.rows.invalidate();
        self.stack.retain(ActiveOverlay::has_project_preview);
    }

    pub(crate) fn open_sheet(&mut self, sheet: ActiveOverlay) {
        self.clear_sheets();
        self.push(sheet);
    }

    pub(crate) fn is_preview_browser(&self) -> bool {
        self.stack.iter().any(ActiveOverlay::has_project_preview)
    }

    pub(crate) fn take_preview(&mut self) -> Option<ActiveOverlay> {
        let index = self
            .stack
            .iter()
            .rposition(ActiveOverlay::has_project_preview)?;
        self.rows.invalidate();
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

    pub(crate) fn project_replacement_pending(&self) -> bool {
        self.stack.iter().any(|frame| match frame {
            ActiveOverlay::Confirm(ConfirmAction::Project(_)) => true,
            ActiveOverlay::FileHub(hub) => hub.saving_before_replacement(),
            _ => false,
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
            match self.pop() {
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

    pub(crate) fn finish_file_hub(&mut self, dispatch: file_hub::FileHubDispatch) {
        self.rows.invalidate();
        dispatch.restore(self.stack.iter_mut().filter_map(|frame| match frame {
            ActiveOverlay::FileHub(hub) => Some(hub.as_mut()),
            _ => None,
        }));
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
        match self.pop_if(|top| matches!(top, ActiveOverlay::Search { .. }))? {
            ActiveOverlay::Search { query, origin } => Some((query, origin)),
            _ => None,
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
    pub take_generation: u64,
    pub event_count: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct TakeSummaryCache {
    pub key: TakeSummaryCacheKey,
    pub valid_through: u64,
    pub review_error: Option<String>,
    pub title: String,
    pub bars: Vec<CachedTakeBar>,
    pub events: Vec<crate::view::TakeEventMarker>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TakeRetention {
    /// A rolling capture or an automatically kept session journal.
    Unkept,
    Saved,
    /// Persistence failed. Only a successful explicit save or discard releases this take.
    NeedsRecovery,
}

/// The file a session wrote for a take while it was played.
enum TakeFile {
    Whole(PathBuf),
    /// Writing stopped partway, so only the take in memory has everything.
    Partial(PathBuf),
}

/// How a recording ended, to be said along with whatever ended it.
#[must_use = "say what became of the recording, or a file that would not go is never mentioned"]
#[derive(Default)]
pub(crate) struct TakeEnd {
    pub(crate) has_take: bool,
    leftover: Option<String>,
}

impl TakeEnd {
    /// Try to delete a file nobody needs, and remember it if it won't go.
    fn deleting(io: &dyn crate::HostIo, what: &str, path: Option<PathBuf>) -> Self {
        let leftover = path.and_then(|path| {
            let error = io.remove_file(&path).err()?;
            let (cause, path) = (error.root_cause(), path.display());
            Some(format!("{what} is still there: {cause} at {path}"))
        });
        Self {
            has_take: false,
            leftover,
        }
    }

    /// `message`, and then any file that would not go.
    pub(crate) fn after(self, message: impl Into<String>) -> String {
        match self.leftover {
            Some(leftover) => format!("{} · {leftover}", message.into()),
            None => message.into(),
        }
    }

    /// Say it after whatever the status line already says.
    pub(crate) fn add_to(self, feedback: &mut crate::feedback::Feedback) {
        if let Some(leftover) = self.leftover {
            feedback.append_note(leftover);
        }
    }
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
    active_retention: TakeRetention,
    last_retention: TakeRetention,
    pub(crate) active: Option<cadence_core::take::TakeJournal>,
    pub(crate) last: Option<cadence_core::take::Take>,
    last_file: Option<TakeFile>,
    pub(crate) session_dir: Option<PathBuf>,
    pub(crate) growing_keeps: overrides::GrowingKeeps,
    pub(crate) generation: u64,
    /// Which performance is in hand. Sealing it changes `generation` but not this.
    performance: u64,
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
            active_retention: TakeRetention::Unkept,
            last_retention: TakeRetention::Unkept,
            active: None,
            last: None,
            last_file: None,
            session_dir: None,
            growing_keeps: Default::default(),
            generation: 0,
            performance: 0,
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

    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.summary_cache.get_mut().take();
    }

    fn retention(&self) -> TakeRetention {
        if self.active.is_some() {
            self.active_retention
        } else {
            self.last_retention
        }
    }

    pub(crate) fn recovery_notice(&self) -> Option<&'static str> {
        (self.retention() == TakeRetention::NeedsRecovery)
            .then_some("Take write failed · use Save Take to retry or discard the take")
    }

    /// A failed write must be resolved before leaving or recording over this performance.
    pub fn require_saved_recovery(&self) -> anyhow::Result<()> {
        if let Some(message) = self.recovery_notice() {
            anyhow::bail!(message);
        }
        Ok(())
    }

    pub(crate) fn event_count(&self) -> Option<usize> {
        match &self.active {
            Some(journal) => Some(journal.len()),
            None => self.last.as_ref().map(|take| take.events.len()),
        }
    }

    /// A failed write protects even a performance with no changes.
    pub(crate) fn needs_confirmation(&self) -> bool {
        match self.retention() {
            TakeRetention::Saved => false,
            TakeRetention::NeedsRecovery => true,
            TakeRetention::Unkept => self.event_count().is_some_and(|count| count > 0),
        }
    }

    pub(crate) fn record(&mut self, landed: &[cadence_core::live::Landed]) {
        let Some(journal) = &mut self.active else {
            return;
        };
        let before = journal.len();
        journal.record(landed);
        if journal.len() != before && self.active_retention == TakeRetention::Saved {
            self.active_retention = TakeRetention::Unkept;
        }
    }

    pub(crate) fn performance(&self) -> u64 {
        self.performance
    }

    fn take_up_another(&mut self) {
        self.performance = self.performance.wrapping_add(1);
        self.bump_generation();
    }

    pub(crate) fn require_material(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.has_material(), "No take has been recorded yet");
        Ok(())
    }

    pub(crate) fn has_material(&self) -> bool {
        self.active.is_some() || self.last.is_some()
    }

    pub(crate) fn snapshot(&self, next_step: u64) -> Option<cadence_core::take::Take> {
        match &self.active {
            Some(journal) => Some(journal.snapshot(next_step)),
            None => self.last.clone(),
        }
    }

    pub(crate) fn save(
        &mut self,
        io: &dyn crate::HostIo,
        to: &crate::Approved,
        next_step: u64,
    ) -> anyhow::Result<cadence_core::take::Take> {
        use anyhow::Context;
        let take = self
            .snapshot(next_step)
            .context("No take has been recorded yet")?;
        let retention = if self.active.is_some() {
            &mut self.active_retention
        } else {
            &mut self.last_retention
        };
        if let Err(error) = io.save_take(to, &take) {
            if *retention != TakeRetention::Saved {
                *retention = TakeRetention::NeedsRecovery;
            }
            return Err(error.context("Could not save take · use Save Take to retry"));
        }
        *retention = TakeRetention::Saved;
        Ok(take)
    }

    pub(crate) fn start_recording(&mut self, journal: cadence_core::take::TakeJournal) {
        self.active = Some(journal);
        self.active_retention = TakeRetention::Unkept;
        self.take_up_another();
    }

    /// The file that holds all of the last take, if there is one.
    pub(crate) fn last_sealed_path(&self) -> Option<&std::path::Path> {
        match &self.last_file {
            Some(TakeFile::Whole(path)) => Some(path),
            Some(TakeFile::Partial(_)) | None => None,
        }
    }

    /// Seal the rolling recording, then clear old ones to make room. A failed sink still hands its
    /// complete performance to the Take deck, without publishing the partial file as sealed. A
    /// failure to clear leaves this recording safe, so it isn't an error.
    pub(crate) fn finish_recording(
        &mut self,
        io: &dyn crate::HostIo,
        end_step: u64,
    ) -> anyhow::Result<TakeEnd> {
        use cadence_core::store::DEFAULT_UNKEPT_TAKES;
        use cadence_core::take::TakeSealError;
        let Some(journal) = self.active.take() else {
            return Ok(TakeEnd::default());
        };
        self.bump_generation();
        let path = journal.path.clone();
        match journal.seal(end_step) {
            Ok(None) => {
                self.take_up_another();
                Ok(TakeEnd::default())
            }
            Ok(Some(take)) => {
                let leftover = path
                    .as_deref()
                    .and_then(|latest| io.clear_old_takes(latest, DEFAULT_UNKEPT_TAKES).err())
                    .map(|error| format!("{error:#}"));
                self.last = Some(take);
                self.last_file = path.map(TakeFile::Whole);
                self.last_retention = self.active_retention;
                Ok(TakeEnd {
                    has_take: true,
                    leftover,
                })
            }
            Err(TakeSealError::Write { source, take }) => {
                self.last = Some(*take);
                self.last_file = path.map(TakeFile::Partial);
                self.last_retention = TakeRetention::NeedsRecovery;
                Err(source.context("Take retained in memory · use Save Take to retry"))
            }
            Err(TakeSealError::Discard(_)) => {
                self.take_up_another();
                Ok(TakeEnd::deleting(io, "An empty recording", path))
            }
        }
    }

    pub(crate) fn load(&mut self, take: cadence_core::take::Take, path: Option<PathBuf>) {
        self.last = Some(take);
        self.last_file = path.map(TakeFile::Whole);
        self.last_retention = TakeRetention::Saved;
        self.cursor_bar = 0;
        self.clear_marks();
        self.take_up_another();
    }

    /// Drop the take on show and the file its session wrote. That is the rolling one while it
    /// rolls, and the take before it is then on show again.
    pub(crate) fn discard(&mut self, io: &dyn crate::HostIo, playing: bool) -> Option<TakeEnd> {
        let written = if let Some(rolling) = self.active.take() {
            self.armed &= !playing;
            rolling.path
        } else {
            self.last.take()?;
            let retention = std::mem::replace(&mut self.last_retention, TakeRetention::Unkept);
            let file = self.last_file.take().map(|file| match file {
                TakeFile::Whole(path) | TakeFile::Partial(path) => path,
            });
            file.filter(|_| retention != TakeRetention::Saved)
        };
        self.cursor_bar = 0;
        self.bar_scroll_offset = None;
        self.clear_marks();
        self.take_up_another();
        let own = |path: &PathBuf| {
            let dir = self.session_dir.as_ref();
            dir.is_some_and(|dir| path.starts_with(dir))
        };
        let mut end = TakeEnd::deleting(io, "Its recording", written.filter(own));
        end.has_take = self.last.is_some();
        Some(end)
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
