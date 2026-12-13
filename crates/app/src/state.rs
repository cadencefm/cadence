//! Cohesive state sub-structs, workspace modality, and unified [`OverlayStack`] owned by [`App`].
mod assets;
pub use assets::{AssetCatalogs, SampleRoots};
pub(crate) use assets::{
    CatalogRefresh, PresetSearch, ProjectCatalogs, ResolvedSamples, SampleIntent, SampleRequest,
    ZoneSamples,
};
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
    browser, file_hub, groove_browser, palette, picker, preset_browser, radial, song_props,
    value_editor, ConfirmAction, Navigation, PropertySheet, WorkflowDraft,
};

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

pub(crate) enum ProjectBrowser<'a> {
    Preset(&'a preset_browser::PresetBrowserState),
    Groove(&'a groove_browser::GrooveBrowserState),
}

impl ActiveOverlay {
    pub(crate) fn project_browser(&self) -> Option<ProjectBrowser<'_>> {
        match self {
            Self::PresetBrowser(browser) => Some(ProjectBrowser::Preset(browser)),
            Self::GrooveBrowser(browser) => Some(ProjectBrowser::Groove(browser)),
            _ => None,
        }
    }
}

/// A preview may sit below Help or another sheet. A rejected command returns
/// it to the same depth and preserves outstanding hits on unchanged rows.
pub(crate) struct SuspendedBrowser {
    index: usize,
    frame: ActiveOverlay,
    rows: Generation,
    during: Generation,
    rack_view: Option<crate::workspace::RackCheckpoint>,
    message: String,
}

impl SuspendedBrowser {
    pub(crate) fn rack_view(&self) -> Option<crate::workspace::RackCheckpoint> {
        self.rack_view
    }

    pub(crate) fn take_message(&mut self) -> String {
        std::mem::take(&mut self.message)
    }

    pub(crate) fn resume(self, stack: &mut OverlayStack) {
        stack
            .stack
            .insert(self.index.min(stack.stack.len()), self.frame);
        if stack.rows == self.during {
            stack.rows = self.rows;
        } else {
            stack.rows.invalidate();
        }
    }
}
/// Hierarchical stack of open overlays (`Radial -> ValueInput`, `Workflow -> Browser`,
/// `SongProperties -> Picker`, `FileHub -> Confirm`, `Tutorial -> Palette -> Inspect`, etc.).
#[derive(Default)]
pub(crate) struct OverlayStack {
    pending_dialog: Option<Generation>,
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
    ($variant:ident, $state:ty, $get:ident, $get_mut:ident $(, $take:ident)?) => {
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

        $(pub(crate) fn $take(&mut self) -> Option<Box<$state>> {
            match self.pop_if(|top| matches!(top, ActiveOverlay::$variant(_)))? {
                ActiveOverlay::$variant(value) => Some(value),
                _ => None,
            }
        })?
    };
}

/// An overlay can finish locally or require a coordinated session operation.
pub(crate) enum Dismissal {
    Done,
    CancelConfirmation,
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
            Some(FileHub(_)) => {}
            Some(Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                self.help.clear_search();
            }
            Some(Settings) => {
                self.settings.clear_editing();
            }
            Some(Confirm(_)) => return Dismissal::CancelConfirmation,
            Some(ArrangementInspect) => {
                self.pop();
                return Dismissal::ReleaseNotes;
            }
            Some(Card { .. } | SongProperties(_) | Palette(_) | ValueInput(_)) => {}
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

    pub(crate) fn close_file_hub(&mut self) {
        self.take_file_hub();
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
        preset_browser_mut
    );
    boxed_overlay!(
        GrooveBrowser,
        groove_browser::GrooveBrowserState,
        groove_browser,
        groove_browser_mut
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
        self.stack.retain(|frame| frame.project_browser().is_some());
    }

    pub(crate) fn open_sheet(&mut self, sheet: ActiveOverlay) {
        self.clear_sheets();
        self.push(sheet);
    }

    fn project_browser(&self) -> Option<(usize, ProjectBrowser<'_>)> {
        self.stack
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, frame)| Some((index, frame.project_browser()?)))
    }

    pub(crate) fn is_preview_browser(&self) -> bool {
        self.project_browser().is_some()
    }

    pub(crate) fn suspend_browser(
        &mut self,
        doc: &crate::Document,
    ) -> anyhow::Result<Option<SuspendedBrowser>> {
        let Some((index, browser)) = self.project_browser() else {
            return Ok(None);
        };
        let (rack_view, message) = match browser {
            ProjectBrowser::Preset(browser) => (
                Some(browser.session.checked_original(doc)?.rack_ui),
                format!("Preset preview cancelled · restored {}", browser.rack_name),
            ),
            ProjectBrowser::Groove(browser) => {
                browser.session.checked_original(doc)?;
                (
                    None,
                    format!(
                        "Groove preview cancelled · restored {}",
                        browser.device_name
                    ),
                )
            }
        };
        Ok(Some(SuspendedBrowser {
            index,
            frame: self.stack.remove(index),
            rows: std::mem::take(&mut self.rows),
            during: self.rows.clone(),
            rack_view,
            message,
        }))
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
