//! Composable Earned-Split Floating `Sheet` modal engine (`docs/spec/workspace-and-interaction.md` §9.2):
//! `SheetLayout::{SinglePane, SplitPane}`, `SheetBody::{TaggedForm, FilterList}`,
//! Modal Filter Law, centralized `Ctrl`/`Alt` modifier guard, Title-priority fuzzy ranking,
//! and non-destructive `PreviewSession`.

pub mod builders;
pub mod catalogs;
pub mod preview;

pub use preview::{ActivePreviewKind, PreviewSession};

use crate::action::Action;
use crate::commands::CommandIntent;
use crate::host_io::{AssetRootKind, TakeCatalogEntry};
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use cadence_core::graph::{NodeId, SafeTag, SubgraphPreset, ValueScale};
use std::path::PathBuf;

/// Named SPOT score bands for Title-priority fuzzy ranking in `FilterList` sheets.
/// Bands are strictly separated so higher tiers always outrank lower tiers regardless of length.
const SCORE_TITLE_EXACT: i32 = 10_000;
const SCORE_TITLE_PREFIX: i32 = 8_000;
const SCORE_TITLE_WORD_BOUNDARY: i32 = 6_000;
const SCORE_TITLE_SUBSTRING: i32 = 4_000;
const SCORE_TITLE_ALL_TOKENS: i32 = 3_200;
const SCORE_TITLE_SUBSEQUENCE: i32 = 2_000;
const SCORE_BADGE_MATCH: i32 = 1_000;
const SCORE_SUBTITLE_WORD_BOUNDARY: i32 = 600;
const SCORE_SUBTITLE_SUBSTRING: i32 = 400;
const SCORE_SUBTITLE_SUBSEQUENCE: i32 = 100;
const SCORE_COMBINED_ALL_TOKENS: i32 = 40;
const SCORE_COMBINED_SUBSEQUENCE: i32 = 10;

const MAX_POS_PENALTY: i32 = 500;
const MAX_LEN_PENALTY: i32 = 200;
const SUBSEQ_BONUS_MIN: i32 = -400;
const SUBSEQ_BONUS_MAX: i32 = 800;
const SUBTITLE_POS_PENALTY_MAX: i32 = 150;
const SUBTITLE_SUBSEQ_MIN: i32 = -80;
const SUBTITLE_SUBSEQ_MAX: i32 = 200;

/// Format a count with grammatically accurate singular/plural nouns (`"1 bar"` vs `"2 bars"`).
#[inline]
pub fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// Earned-Split layout choice for an open [`SheetSession`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetLayout {
    /// Focused full-width list or tagged form with no right-hand preview pane.
    SinglePane,
    /// Dual-pane modal where a live preview, diagnostic card, or file inspector adds value.
    SplitPane,
}

/// High-level surface represented by an open [`SheetSession`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetKind {
    Settings,
    SongProperties,
    Devices,
    Browser { target_sampler: Option<NodeId> },
    FileHub,
    TakeJournal,
    CommandPalette,
    Help,
}

/// Strongly typed row identifier for `SheetBody::TaggedForm` live hot-apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormFieldId {
    Theme,
    UiScale,
    FontFamily,
    ShowTopBarCpu,
    TopBarMeter,
    ShowKeyHints,
    OutputDevice,
    SampleRate,
    BufferSize,
    InputDevice,
    InputMode,
    InputMonitor,
    LatencyTrim,
    TriggerTestTone,
    MidiInPort,
    MidiOutPort,
    MidiProfile,
    MidiEncoderMode,
    MidiPickup,
    MidiPadMode,
    MidiBinding(u64),
    DefaultBpm,
    DefaultRootMidi,
    DefaultScale,
    AutoRecordTakes,
    SampleDirs,
    SampleDirItem(usize),
    PresetDirs,
    PresetDirItem(usize),
    SongTitle,
    SongTempo,
    SongTimeSignature,
    SongKeyRoot,
    SongScale,
    SongSwing,
    SongEndRule,
    SongStartSection,
}

/// Interactive control widget backing one `FormRow` inside `SheetBody::TaggedForm`.
#[derive(Clone, Debug, PartialEq)]
pub enum FormControl {
    Toggle(bool),
    SegmentedChoice {
        options: Vec<String>,
        selected: usize,
    },
    ContinuousBar {
        norm: f32,
        scale: ValueScale,
        default_norm: f32,
    },
    PopupList {
        options: Vec<String>,
        selected: usize,
    },
    TextPath {
        text: String,
    },
    Trigger {
        action_label: String,
    },
}

/// One `{h, j, k, l}`-free tagged setting row in `SheetBody::TaggedForm`.
#[derive(Clone, Debug, PartialEq)]
pub struct FormRow {
    pub tag: SafeTag,
    pub field: FormFieldId,
    pub label: String,
    pub control: FormControl,
}

impl FormRow {
    pub fn value_label(&self) -> String {
        if matches!(
            self.field,
            FormFieldId::DefaultRootMidi | FormFieldId::SongKeyRoot
        ) {
            if let FormControl::ContinuousBar { norm, scale, .. } = &self.control {
                let midi = scale.denormalize(*norm).round().clamp(0.0, 127.0) as u8;
                return format!("{} ({midi})", cadence_core::music::note_name(midi));
            }
        }
        match &self.control {
            FormControl::Toggle(v) => if *v { "On" } else { "Off" }.into(),
            FormControl::SegmentedChoice { options, selected }
            | FormControl::PopupList { options, selected } => options
                .get(*selected)
                .cloned()
                .unwrap_or_else(|| "-".into()),
            FormControl::ContinuousBar { norm, scale, .. } => scale.format(*norm),
            FormControl::TextPath { text } => {
                if text.is_empty() {
                    "(none)".into()
                } else {
                    text.clone()
                }
            }
            FormControl::Trigger { action_label } => action_label.clone(),
        }
    }
}

/// Native OS file dialog action requested from the File Hub sheet or Action Palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePromptKind {
    OpenProject,
    SaveProjectAs,
    SaveBundleFolder,
    ExportWav { stems: bool },
    ImportExternal,
}

/// Executable payload carried by an item in `SheetBody::FilterList`.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterItemPayload {
    SamplePath {
        label: String,
        path: PathBuf,
    },
    SubgraphPreset(SubgraphPreset),
    Directory(PathBuf),
    FileAction(Action),
    FilePrompt(FilePromptKind),
    TakeEntry(TakeCatalogEntry),
    OpenTakeJournal,
    OpenSongProperties,
    Command(CommandIntent),
    HelpEntry {
        chord: String,
        scope: String,
        summary: String,
    },
}

/// One searchable entry inside `SheetBody::FilterList`.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterItem {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub root: Option<AssetRootKind>,
    pub category: Option<&'static str>,
    pub payload: FilterItemPayload,
}

/// Interactive body pane of a [`SheetSession`].
#[derive(Clone, Debug, PartialEq)]
pub enum SheetBody {
    TaggedForm {
        rows: Vec<FormRow>,
        focused: usize,
        text_edit: Option<String>,
    },
    FilterList {
        query: String,
        query_focused: bool,
        scopes: Vec<String>,
        active_scope: usize,
        all_items: Vec<FilterItem>,
        selected: usize,
    },
}

/// Outcome of routing one [`KeyEvent`] through [`SheetSession::handle_key`].
#[derive(Clone, Debug, PartialEq)]
pub enum SheetStepOutcome {
    Consumed,
    Close,
    SwitchTab(usize),
    BrowseDir(PathBuf),
    NativeFileDialog(FilePromptKind),
    HotApplyForm {
        field: FormFieldId,
        control: FormControl,
    },
    DeleteFormRow(FormFieldId),
    ActivateItem(FilterItemPayload),
    PreviewItem(FilterItemPayload),
    StopPreview,
}

/// Active floating Earned-Split `Sheet` modal session.
#[derive(Clone, Debug)]
pub struct SheetSession {
    pub kind: SheetKind,
    pub title: String,
    pub tabs: Vec<String>,
    pub active_tab: usize,
    pub body: SheetBody,
    pub auto_audition: bool,
    /// Active working directory for keyboard-native `FileHub` directory browsing.
    pub browse_dir: PathBuf,
}

impl SheetSession {
    /// Earned-Split layout decision for this sheet and its active tab.
    #[inline]
    pub fn layout(&self) -> SheetLayout {
        match (self.kind, self.active_tab) {
            (SheetKind::Settings, 1 | 2)
            | (SheetKind::Devices, _)
            | (SheetKind::Browser { .. }, _)
            | (SheetKind::TakeJournal, _)
            | (SheetKind::FileHub, _) => SheetLayout::SplitPane,
            (SheetKind::Settings, _)
            | (SheetKind::SongProperties, _)
            | (SheetKind::CommandPalette, _)
            | (SheetKind::Help, _) => SheetLayout::SinglePane,
        }
    }

    /// True when this sheet has multiple top-level tabs and should render a tab strip.
    #[inline]
    pub fn show_tab_bar(&self) -> bool {
        self.tabs.len() > 1
    }

    /// True strictly on the `Browser (gs)` sheet while a [`PreviewSession`] is actively
    /// auditioning a sample or hot-swapped sub-graph preset.
    #[inline]
    pub fn is_live_preview_active(&self, preview: Option<&PreviewSession>) -> bool {
        matches!(self.kind, SheetKind::Browser { .. })
            && preview.is_some_and(|session| session.active().is_some())
    }

    /// Return the currently filtered items for `FilterList` sheets, ranked with Title-priority scoring.
    pub fn filtered_items(&self) -> Vec<&FilterItem> {
        let SheetBody::FilterList {
            query,
            scopes,
            active_scope,
            all_items,
            ..
        } = &self.body
        else {
            return Vec::new();
        };
        let scope_filter = scopes.get(*active_scope).map(String::as_str);
        let q = query.trim().to_ascii_lowercase();
        let mut scored: Vec<(i32, usize, &FilterItem)> = all_items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                if let (Some(sf), Some(item_root)) = (scope_filter, item.root) {
                    if sf != "All" && sf != item_root.label() {
                        return None;
                    }
                } else if let (Some(sf), Some(cat)) = (scope_filter, item.category) {
                    if sf != "All" && sf != cat {
                        return None;
                    }
                }
                if q.is_empty() {
                    return Some((0, idx, item));
                }
                score_filter_item(&q, item).map(|s| (s, idx, item))
            })
            .collect();
        if !q.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        scored.into_iter().map(|(_, _, item)| item).collect()
    }

    pub fn selected_filter_item(&self) -> Option<&FilterItem> {
        let SheetBody::FilterList { selected, .. } = &self.body else {
            return None;
        };
        let items = self.filtered_items();
        items
            .get((*selected).min(items.len().saturating_sub(1)))
            .copied()
    }

    #[inline]
    pub fn blocks_space_transport(&self) -> bool {
        match &self.body {
            SheetBody::TaggedForm { text_edit, .. } => text_edit.is_some(),
            SheetBody::FilterList { query_focused, .. } => *query_focused,
        }
    }

    /// Route one [`KeyEvent`] inside the open floating `Sheet`.
    pub fn handle_key(&mut self, key: KeyEvent) -> SheetStepOutcome {
        // Inline `TextPath` edit inside `TaggedForm` with centralized `Ctrl`/`Alt` modifier guard.
        if let SheetBody::TaggedForm {
            rows,
            focused,
            text_edit: Some(buf),
        } = &mut self.body
        {
            if key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && matches!(key.code, KeyCode::Char('u' | 'U'))
                {
                    buf.clear();
                }
                return SheetStepOutcome::Consumed;
            }
            match key.code {
                KeyCode::Esc => {
                    if let SheetBody::TaggedForm { text_edit, .. } = &mut self.body {
                        *text_edit = None;
                    }
                    return SheetStepOutcome::Consumed;
                }
                KeyCode::Backspace => {
                    buf.pop();
                    return SheetStepOutcome::Consumed;
                }
                KeyCode::Enter => {
                    let committed = buf.clone();
                    let idx = (*focused).min(rows.len().saturating_sub(1));
                    if let Some(row) = rows.get_mut(idx) {
                        row.control = FormControl::TextPath { text: committed };
                        let field = row.field;
                        let control = row.control.clone();
                        if let SheetBody::TaggedForm { text_edit, .. } = &mut self.body {
                            *text_edit = None;
                        }
                        return SheetStepOutcome::HotApplyForm { field, control };
                    }
                    return SheetStepOutcome::Consumed;
                }
                KeyCode::Char(c) if !c.is_control() => {
                    buf.push(c);
                    return SheetStepOutcome::Consumed;
                }
                _ => return SheetStepOutcome::Consumed,
            }
        }

        // Modal Filter Law `Esc` transitions:
        // - Query-focused: Action Palette closes immediately if query is empty, else drops to List-Focused;
        //   Browsers/Reference drop from Query-Focused back to List-Focused.
        // - List-focused / TaggedForm: closes the sheet.
        if key.code == KeyCode::Esc {
            if let SheetBody::FilterList {
                query,
                query_focused,
                ..
            } = &mut self.body
            {
                if *query_focused {
                    if self.kind == SheetKind::CommandPalette && query.is_empty() {
                        return SheetStepOutcome::Close;
                    }
                    *query_focused = false;
                    return SheetStepOutcome::Consumed;
                }
            }
            return SheetStepOutcome::Close;
        }

        let typing_query = matches!(
            &self.body,
            SheetBody::FilterList {
                query_focused: true,
                ..
            }
        );
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Unified `Tab` / `Shift+Tab`, `H / L` (`Shift+Left / Shift+Right`), and `1..N` tab switching
        // across all multi-tab sheets (`Settings`, `Devices`, `Browser`, `FileHub`, `Help`).
        if !ctrl {
            if self.tabs.len() > 1 {
                let len = self.tabs.len();
                match (key.code, shift) {
                    (KeyCode::Tab, false) if !alt => {
                        return SheetStepOutcome::SwitchTab((self.active_tab + 1) % len);
                    }
                    (KeyCode::BackTab, _) | (KeyCode::Tab, true) if !alt => {
                        return SheetStepOutcome::SwitchTab((self.active_tab + len - 1) % len);
                    }
                    (KeyCode::Char('H'), _) | (KeyCode::Left, true) if !typing_query => {
                        return SheetStepOutcome::SwitchTab((self.active_tab + len - 1) % len);
                    }
                    (KeyCode::Char('L'), _) | (KeyCode::Right, true) if !typing_query => {
                        return SheetStepOutcome::SwitchTab((self.active_tab + 1) % len);
                    }
                    (KeyCode::Char(d @ '1'..='9'), _) if !typing_query || alt => {
                        let idx = (d as usize) - ('1' as usize);
                        if idx < len {
                            return SheetStepOutcome::SwitchTab(idx);
                        }
                    }
                    _ => {}
                }
            } else if let SheetBody::FilterList {
                scopes,
                active_scope,
                selected,
                ..
            } = &mut self.body
            {
                let slen = scopes.len();
                if slen > 1 {
                    match (key.code, shift) {
                        (KeyCode::Char('H'), _) | (KeyCode::Left, true) if !typing_query => {
                            *active_scope = (*active_scope + slen - 1) % slen;
                            self.active_tab = *active_scope;
                            *selected = 0;
                            return SheetStepOutcome::Consumed;
                        }
                        (KeyCode::Char('L'), _) | (KeyCode::Right, true) if !typing_query => {
                            *active_scope = (*active_scope + 1) % slen;
                            self.active_tab = *active_scope;
                            *selected = 0;
                            return SheetStepOutcome::Consumed;
                        }
                        (KeyCode::Char(d @ '1'..='9'), _) if !typing_query || alt => {
                            let idx = (d as usize) - ('1' as usize);
                            if idx < slen {
                                *active_scope = idx;
                                self.active_tab = idx;
                                *selected = 0;
                                return SheetStepOutcome::Consumed;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        match &mut self.body {
            SheetBody::TaggedForm {
                rows,
                focused,
                text_edit,
            } => {
                if rows.is_empty() {
                    return SheetStepOutcome::Consumed;
                }
                *focused = (*focused).min(rows.len() - 1);

                let no_ctrl_alt = !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);

                // Delete focused MIDI binding via `d`, `x`, or `Backspace`.
                if matches!(rows[*focused].field, FormFieldId::MidiBinding(_))
                    && matches!(key.code, KeyCode::Char('d' | 'x') | KeyCode::Backspace)
                    && no_ctrl_alt
                {
                    return SheetStepOutcome::DeleteFormRow(rows[*focused].field);
                }

                // Delete focused multi-row Sample/Preset directory item via `x` or `Backspace`.
                if matches!(
                    rows[*focused].field,
                    FormFieldId::SampleDirItem(_) | FormFieldId::PresetDirItem(_)
                ) && matches!(key.code, KeyCode::Char('x') | KeyCode::Backspace)
                    && no_ctrl_alt
                {
                    return SheetStepOutcome::DeleteFormRow(rows[*focused].field);
                }

                // `j / k` (`Down / Up`) row walk.
                match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        *focused = (*focused + 1) % rows.len();
                        return SheetStepOutcome::Consumed;
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        *focused = (*focused + rows.len() - 1) % rows.len();
                        return SheetStepOutcome::Consumed;
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        return step_form_row(&mut rows[*focused], -1, text_edit);
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        return step_form_row(&mut rows[*focused], 1, text_edit);
                    }
                    KeyCode::Enter => {
                        return activate_form_row(&mut rows[*focused], text_edit);
                    }
                    _ => {}
                }

                // 1-key `SafeTag` chorded row focus.
                if let Some(ch) = key.plain_char() {
                    if ch.is_ascii_lowercase() {
                        if let Some(tag) = SafeTag::from_char(ch) {
                            if let Some(idx) = rows.iter().position(|r| r.tag == tag) {
                                *focused = idx;
                                if matches!(rows[idx].control, FormControl::Trigger { .. })
                                    && !matches!(rows[idx].field, FormFieldId::MidiBinding(_))
                                {
                                    return SheetStepOutcome::HotApplyForm {
                                        field: rows[idx].field,
                                        control: rows[idx].control.clone(),
                                    };
                                }
                                return SheetStepOutcome::Consumed;
                            }
                        }
                    }
                }
                SheetStepOutcome::Consumed
            }
            SheetBody::FilterList { .. } => self.handle_filter_list_key(key),
        }
    }

    fn preview_selected_item(&self) -> SheetStepOutcome {
        if !matches!(self.kind, SheetKind::Browser { .. }) {
            return SheetStepOutcome::Consumed;
        }
        match self.selected_filter_item().map(|i| &i.payload) {
            Some(
                payload @ (FilterItemPayload::SamplePath { .. }
                | FilterItemPayload::SubgraphPreset(_)),
            ) => SheetStepOutcome::PreviewItem(payload.clone()),
            _ => SheetStepOutcome::Consumed,
        }
    }

    fn handle_filter_list_key(&mut self, key: KeyEvent) -> SheetStepOutcome {
        // Centralized `Ctrl`/`Alt` modifier gate: control/alt chords NEVER leak characters into `query`.
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                match key.code {
                    KeyCode::Char('a' | 'A') if matches!(self.kind, SheetKind::Browser { .. }) => {
                        self.auto_audition = !self.auto_audition;
                        if self.auto_audition {
                            return self.preview_selected_item();
                        }
                        return SheetStepOutcome::StopPreview;
                    }
                    KeyCode::Char(' ') if matches!(self.kind, SheetKind::Browser { .. }) => {
                        return self.preview_selected_item();
                    }
                    KeyCode::Char('u' | 'U') => {
                        if let SheetBody::FilterList {
                            query, selected, ..
                        } = &mut self.body
                        {
                            query.clear();
                            *selected = 0;
                        }
                        return SheetStepOutcome::Consumed;
                    }
                    KeyCode::Char('j' | 'J' | 'n' | 'N') => return self.move_filter_selection(1),
                    KeyCode::Char('k' | 'K' | 'p' | 'P') => return self.move_filter_selection(-1),
                    _ => {}
                }
            }
            return SheetStepOutcome::Consumed;
        }

        let query_focused = matches!(
            &self.body,
            SheetBody::FilterList {
                query_focused: true,
                ..
            }
        );

        match key.code {
            KeyCode::Down => self.move_filter_selection(1),
            KeyCode::Up => self.move_filter_selection(-1),
            KeyCode::Left if !query_focused => self.step_tabs_or_scope(-1),
            KeyCode::Right if !query_focused => self.step_tabs_or_scope(1),
            KeyCode::Tab => {
                // Single-tab sheets (`CommandPalette`, `TakeJournal`, `Help`):
                // Action Palette in Query-Focused mode moves selection; otherwise cycles scopes.
                let delta = if key.modifiers.contains(KeyModifiers::SHIFT) {
                    -1
                } else {
                    1
                };
                if self.kind == SheetKind::CommandPalette && query_focused {
                    return self.move_filter_selection(delta);
                }
                let single_scope = matches!(
                    &self.body,
                    SheetBody::FilterList { scopes, .. } if scopes.len() <= 1
                );
                if single_scope && query_focused {
                    return self.move_filter_selection(delta);
                }
                self.cycle_scope(delta)
            }
            KeyCode::BackTab => {
                if self.kind == SheetKind::CommandPalette && query_focused {
                    return self.move_filter_selection(-1);
                }
                let single_scope = matches!(
                    &self.body,
                    SheetBody::FilterList { scopes, .. } if scopes.len() <= 1
                );
                if single_scope && query_focused {
                    return self.move_filter_selection(-1);
                }
                self.cycle_scope(-1)
            }
            KeyCode::Backspace => {
                if query_focused {
                    if let SheetBody::FilterList {
                        query, selected, ..
                    } = &mut self.body
                    {
                        query.pop();
                        *selected = 0;
                    }
                } else if self.kind == SheetKind::FileHub
                    && matches!(
                        self.active_tab,
                        catalogs::FILE_HUB_TAB_BROWSE | catalogs::FILE_HUB_TAB_IMPORT
                    )
                {
                    if let Some(parent) = self.browse_dir.parent() {
                        if parent != self.browse_dir {
                            return SheetStepOutcome::BrowseDir(parent.to_path_buf());
                        }
                    }
                }
                SheetStepOutcome::Consumed
            }
            KeyCode::Enter => {
                if let Some(item) = self.selected_filter_item() {
                    if let FilterItemPayload::Directory(dir) = &item.payload {
                        return SheetStepOutcome::BrowseDir(dir.clone());
                    }
                    return SheetStepOutcome::ActivateItem(item.payload.clone());
                }
                SheetStepOutcome::Consumed
            }
            KeyCode::Char(c) if !c.is_control() => {
                if !query_focused {
                    match c {
                        'j' => return self.move_filter_selection(1),
                        'k' => return self.move_filter_selection(-1),
                        'h' => return self.step_tabs_or_scope(-1),
                        'l' => return self.step_tabs_or_scope(1),
                        '[' => return self.cycle_scope(-1),
                        ']' => return self.cycle_scope(1),
                        'F' | 'f' if self.kind == SheetKind::FileHub => {
                            let prompt = if self.active_tab == catalogs::FILE_HUB_TAB_IMPORT {
                                FilePromptKind::ImportExternal
                            } else {
                                FilePromptKind::OpenProject
                            };
                            return SheetStepOutcome::NativeFileDialog(prompt);
                        }
                        '/' => {
                            if let SheetBody::FilterList { query_focused, .. } = &mut self.body {
                                *query_focused = true;
                            }
                            return SheetStepOutcome::Consumed;
                        }
                        _ => return SheetStepOutcome::Consumed,
                    }
                }
                if let SheetBody::FilterList {
                    query, selected, ..
                } = &mut self.body
                {
                    query.push(c);
                    *selected = 0;
                }
                SheetStepOutcome::Consumed
            }
            _ => SheetStepOutcome::Consumed,
        }
    }

    fn step_tabs_or_scope(&mut self, delta: isize) -> SheetStepOutcome {
        if self.tabs.len() > 1 {
            let len = self.tabs.len() as isize;
            let next = ((self.active_tab as isize) + delta).rem_euclid(len) as usize;
            return SheetStepOutcome::SwitchTab(next);
        }
        self.cycle_scope(delta)
    }

    fn cycle_scope(&mut self, delta: isize) -> SheetStepOutcome {
        let sync_tab = self.tabs.is_empty();
        if let SheetBody::FilterList {
            scopes,
            active_scope,
            selected,
            ..
        } = &mut self.body
        {
            if scopes.len() > 1 {
                let len = scopes.len() as isize;
                *active_scope = ((*active_scope as isize) + delta).rem_euclid(len) as usize;
                if sync_tab {
                    self.active_tab = *active_scope;
                }
                *selected = 0;
            }
        }
        SheetStepOutcome::Consumed
    }

    fn move_filter_selection(&mut self, delta: isize) -> SheetStepOutcome {
        let count = self.filtered_items().len();
        if count == 0 {
            return SheetStepOutcome::Consumed;
        }
        if let SheetBody::FilterList { selected, .. } = &mut self.body {
            let cur = (*selected).min(count - 1) as isize;
            *selected = (cur + delta).rem_euclid(count as isize) as usize;
        }
        if self.auto_audition && matches!(self.kind, SheetKind::Browser { .. }) {
            return self.preview_selected_item();
        }
        SheetStepOutcome::Consumed
    }

    /// Direct O(1) pointer tab selection (`tab_index`).
    pub fn select_tab_direct(&mut self, tab_index: usize) -> SheetStepOutcome {
        if self.tabs.len() > 1 {
            if tab_index < self.tabs.len() && tab_index != self.active_tab {
                return SheetStepOutcome::SwitchTab(tab_index);
            }
            return SheetStepOutcome::Consumed;
        }
        self.select_scope_direct(tab_index)
    }

    /// Direct O(1) pointer scope filter pill selection (`scope_index`).
    pub fn select_scope_direct(&mut self, scope_index: usize) -> SheetStepOutcome {
        let sync_tab = self.tabs.is_empty();
        if let SheetBody::FilterList {
            scopes,
            active_scope,
            selected,
            query_focused,
            ..
        } = &mut self.body
        {
            if scope_index < scopes.len() && scope_index != *active_scope {
                *query_focused = false;
                *active_scope = scope_index;
                if sync_tab {
                    self.active_tab = scope_index;
                }
                *selected = 0;
            }
        }
        SheetStepOutcome::Consumed
    }

    /// Direct O(1) pointer focus on the search query input.
    pub fn focus_search_direct(&mut self) -> SheetStepOutcome {
        if let SheetBody::FilterList { query_focused, .. } = &mut self.body {
            *query_focused = true;
        }
        SheetStepOutcome::Consumed
    }

    /// Direct O(1) pointer toggle of Browser auto-audition (`Ctrl+A`).
    pub fn toggle_auto_audition_direct(&mut self) -> SheetStepOutcome {
        if !matches!(self.kind, SheetKind::Browser { .. }) {
            return SheetStepOutcome::Consumed;
        }
        self.auto_audition = !self.auto_audition;
        if self.auto_audition {
            self.preview_selected_item()
        } else {
            SheetStepOutcome::StopPreview
        }
    }

    /// Direct O(1) pointer selection or activation of `row_index` in a `FilterList` sheet.
    pub fn click_filter_row_direct(
        &mut self,
        row_index: usize,
        activate: bool,
    ) -> SheetStepOutcome {
        let count = self.filtered_items().len();
        if count == 0 {
            return SheetStepOutcome::Consumed;
        }
        let target = row_index.min(count - 1);
        let already_selected = match &mut self.body {
            SheetBody::FilterList { selected, .. } => {
                let was = *selected == target;
                *selected = target;
                was
            }
            _ => false,
        };
        if activate || already_selected {
            if let Some(item) = self.selected_filter_item() {
                if let FilterItemPayload::Directory(dir) = &item.payload {
                    return SheetStepOutcome::BrowseDir(dir.clone());
                }
                return SheetStepOutcome::ActivateItem(item.payload.clone());
            }
            return SheetStepOutcome::Consumed;
        }
        if self.auto_audition && matches!(self.kind, SheetKind::Browser { .. }) {
            return self.preview_selected_item();
        }
        SheetStepOutcome::Consumed
    }

    /// Direct O(1) pointer click/cycle on `row_index` in a `TaggedForm` sheet.
    pub fn click_form_row_direct(
        &mut self,
        row_index: usize,
        delta: Option<i32>,
    ) -> SheetStepOutcome {
        let SheetBody::TaggedForm {
            rows,
            focused,
            text_edit,
        } = &mut self.body
        else {
            return SheetStepOutcome::Consumed;
        };
        let Some(row) = rows.get_mut(row_index) else {
            return SheetStepOutcome::Consumed;
        };
        *focused = row_index;
        match delta {
            Some(d) => step_form_row(row, d, text_edit),
            None => activate_form_row(row, text_edit),
        }
    }

    /// Direct O(1) pointer wheel scrolling over `FilterList` or `TaggedForm` rows
    /// (`delta < 0` moves up, `delta > 0` moves down).
    pub fn scroll_rows_direct(&mut self, delta: isize) -> SheetStepOutcome {
        if delta == 0 {
            return SheetStepOutcome::Consumed;
        }
        match &mut self.body {
            SheetBody::FilterList { .. } => {
                let count = self.filtered_items().len();
                if count == 0 {
                    return SheetStepOutcome::Consumed;
                }
                if let SheetBody::FilterList { selected, .. } = &mut self.body {
                    let cur = (*selected).min(count - 1) as isize;
                    *selected = (cur + delta).clamp(0, (count - 1) as isize) as usize;
                }
                if self.auto_audition && matches!(self.kind, SheetKind::Browser { .. }) {
                    return self.preview_selected_item();
                }
                SheetStepOutcome::Consumed
            }
            SheetBody::TaggedForm {
                rows,
                focused,
                text_edit,
            } => {
                if rows.is_empty() {
                    return SheetStepOutcome::Consumed;
                }
                *text_edit = None;
                let cur = (*focused).min(rows.len() - 1) as isize;
                *focused = (cur + delta).clamp(0, (rows.len() - 1) as isize) as usize;
                SheetStepOutcome::Consumed
            }
        }
    }
}

fn step_form_row(
    row: &mut FormRow,
    delta: i32,
    text_edit: &mut Option<String>,
) -> SheetStepOutcome {
    if matches!(row.field, FormFieldId::MidiBinding(_)) {
        return SheetStepOutcome::Consumed;
    }
    match &mut row.control {
        FormControl::Toggle(v) => *v = delta > 0,
        FormControl::SegmentedChoice { options, selected }
        | FormControl::PopupList { options, selected } => {
            if !options.is_empty() {
                let len = options.len() as i32;
                *selected = ((*selected as i32) + delta).rem_euclid(len) as usize;
            }
        }
        FormControl::ContinuousBar { norm, scale, .. } => {
            *norm = scale.nudge(*norm, delta, false);
        }
        FormControl::TextPath { text } => {
            *text_edit = Some(text.clone());
            return SheetStepOutcome::Consumed;
        }
        FormControl::Trigger { .. } => {}
    }
    SheetStepOutcome::HotApplyForm {
        field: row.field,
        control: row.control.clone(),
    }
}

fn activate_form_row(row: &mut FormRow, text_edit: &mut Option<String>) -> SheetStepOutcome {
    if matches!(row.field, FormFieldId::MidiBinding(_)) {
        return SheetStepOutcome::Consumed;
    }
    match &mut row.control {
        FormControl::Toggle(v) => *v = !*v,
        FormControl::SegmentedChoice { options, selected }
        | FormControl::PopupList { options, selected } => {
            if !options.is_empty() {
                *selected = (*selected + 1) % options.len();
            }
        }
        FormControl::ContinuousBar {
            norm, default_norm, ..
        } => {
            *norm = *default_norm;
        }
        FormControl::TextPath { text } => {
            *text_edit = Some(text.clone());
            return SheetStepOutcome::Consumed;
        }
        FormControl::Trigger { .. } => {}
    }
    SheetStepOutcome::HotApplyForm {
        field: row.field,
        control: row.control.clone(),
    }
}

/// Score a [`FilterItem`] against an already lowercased, trimmed `query` with strict
/// Title-priority tiers:
/// `exact title > title prefix > title word-boundary > title substring > title multi-token > title subsequence > badge > subtitle > combined`.
pub fn score_filter_item(query: &str, item: &FilterItem) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let title = item.title.to_ascii_lowercase();
    let subtitle = item.subtitle.to_ascii_lowercase();
    let badge = item.badge.to_ascii_lowercase();

    // 1. Title matches (highest priority tier).
    if title == query {
        return Some(SCORE_TITLE_EXACT);
    }
    if title.starts_with(query) {
        return Some(SCORE_TITLE_PREFIX - (title.len() as i32).min(MAX_POS_PENALTY));
    }
    if let Some(pos) = find_word_boundary_match(&title, query) {
        return Some(
            SCORE_TITLE_WORD_BOUNDARY
                - (pos as i32).min(MAX_POS_PENALTY)
                - (title.len() as i32).min(MAX_LEN_PENALTY),
        );
    }
    if let Some(pos) = title.find(query) {
        return Some(
            SCORE_TITLE_SUBSTRING
                - (pos as i32).min(MAX_POS_PENALTY)
                - (title.len() as i32).min(MAX_LEN_PENALTY),
        );
    }
    if query.contains(char::is_whitespace) && all_tokens_match(&title, query) {
        return Some(SCORE_TITLE_ALL_TOKENS - (title.len() as i32).min(MAX_LEN_PENALTY));
    }
    if let Some(sub) = subsequence_score(query, &title) {
        return Some(SCORE_TITLE_SUBSEQUENCE + sub.clamp(SUBSEQ_BONUS_MIN, SUBSEQ_BONUS_MAX));
    }

    // 2. Shortcut / badge matches.
    if !badge.is_empty() {
        if let Some(pos) = badge.find(query) {
            return Some(SCORE_BADGE_MATCH - (pos as i32).min(MAX_LEN_PENALTY));
        }
    }

    // 3. Subtitle matches.
    if let Some(pos) = find_word_boundary_match(&subtitle, query) {
        return Some(SCORE_SUBTITLE_WORD_BOUNDARY - (pos as i32).min(SUBTITLE_POS_PENALTY_MAX));
    }
    if let Some(pos) = subtitle.find(query) {
        return Some(SCORE_SUBTITLE_SUBSTRING - (pos as i32).min(SUBTITLE_POS_PENALTY_MAX));
    }
    if let Some(sub) = subsequence_score(query, &subtitle) {
        return Some(
            SCORE_SUBTITLE_SUBSEQUENCE + sub.clamp(SUBTITLE_SUBSEQ_MIN, SUBTITLE_SUBSEQ_MAX),
        );
    }

    // 4. Combined cross-field fallback for multi-token or split queries.
    let combined = format!("{title} {subtitle} {badge}");
    if query.contains(char::is_whitespace) && all_tokens_match(&combined, query) {
        return Some(SCORE_COMBINED_ALL_TOKENS);
    }
    subsequence_score(query, &combined)
        .map(|sub| SCORE_COMBINED_SUBSEQUENCE + sub.clamp(SUBTITLE_SUBSEQ_MIN, SUBTITLE_SUBSEQ_MAX))
}

fn is_word_separator(ch: char) -> bool {
    !ch.is_ascii_alphanumeric()
}

fn find_word_boundary_match(haystack: &str, needle: &str) -> Option<usize> {
    let mut offset = 0_usize;
    while let Some(rel) = haystack[offset..].find(needle) {
        let pos = offset + rel;
        let at_boundary = pos == 0
            || haystack[..pos]
                .chars()
                .next_back()
                .is_some_and(is_word_separator);
        if at_boundary {
            return Some(pos);
        }
        let step = haystack[pos..].chars().next().map_or(1, char::len_utf8);
        offset = pos + step;
    }
    None
}

fn all_tokens_match(haystack: &str, query: &str) -> bool {
    let mut saw_token = false;
    for token in query.split_whitespace() {
        saw_token = true;
        if !haystack.contains(token) {
            return false;
        }
    }
    saw_token
}

fn subsequence_score(needle: &str, haystack: &str) -> Option<i32> {
    let mut score = 0_i32;
    let mut prev_matched = false;
    let mut prev_sep = true;
    let mut h_chars = haystack.chars();
    for nc in needle.chars() {
        loop {
            match h_chars.next() {
                Some(hc) if hc == nc => {
                    score += 8;
                    if prev_matched {
                        score += 6;
                    }
                    if prev_sep {
                        score += 10;
                    }
                    prev_matched = true;
                    prev_sep = is_word_separator(hc);
                    break;
                }
                Some(hc) => {
                    score -= 1;
                    prev_matched = false;
                    prev_sep = is_word_separator(hc);
                }
                None => return None,
            }
        }
    }
    Some(score)
}
