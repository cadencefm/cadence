//! Typed modal overlay stack (`ModalStack`, `ActiveOverlay`, `ConfirmDialog`)
//! guaranteeing at most one active top overlay (making split-brain radial + sheet
//! states unrepresentable at compile time).

use crate::radial::RadialSession;
use crate::sheet::SheetSession;
use std::path::PathBuf;

/// Destructive session operation guarded by [`ConfirmDialog`] when `App::dirty()` is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    Quit,
    NewProject { title: Option<String> },
    LoadProject { path: PathBuf },
    ImportExternal { path: PathBuf },
    LoadTake { path: PathBuf },
}

/// Button label shown on dirty-state confirmation modals offering an atomic save before continuing.
pub const SAVE_AND_CONTINUE_LABEL: &str = "Save & Continue [s]";

/// Compact dirty-state safety guard modal payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmDialog {
    pub title: String,
    pub message: String,
    pub save_and_continue_label: Option<String>,
    pub confirm_label: String,
    pub cancel_label: String,
    pub action: ConfirmAction,
}

impl ConfirmDialog {
    /// Construct a dirty-state confirmation dialog for a destructive [`ConfirmAction`].
    pub fn for_dirty_action(action: ConfirmAction) -> Self {
        let (title, message, confirm_label) = match &action {
            ConfirmAction::Quit => (
                "Unsaved Changes".into(),
                "Quit Cadence and discard unsaved project changes?".into(),
                "Quit [y / Enter]".into(),
            ),
            ConfirmAction::NewProject { .. } => (
                "Unsaved Changes".into(),
                "Start a new empty project and discard unsaved changes?".into(),
                "New Project [y / Enter]".into(),
            ),
            ConfirmAction::LoadProject { path } => (
                "Unsaved Changes".into(),
                format!(
                    "Open '{}' and discard unsaved project changes?",
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string())
                ),
                "Open [y / Enter]".into(),
            ),
            ConfirmAction::ImportExternal { path } => (
                "Unsaved Changes".into(),
                format!(
                    "Import '{}' and discard unsaved project changes?",
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string())
                ),
                "Import [y / Enter]".into(),
            ),
            ConfirmAction::LoadTake { path } => (
                "Unsaved Changes".into(),
                format!(
                    "Load take '{}' and discard unsaved project changes?",
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string())
                ),
                "Load Take [y / Enter]".into(),
            ),
        };
        Self {
            title,
            message,
            save_and_continue_label: Some(SAVE_AND_CONTINUE_LABEL.into()),
            confirm_label,
            cancel_label: "Cancel [n / Esc]".into(),
            action,
        }
    }
}

/// Single active modal overlay owned by [`ModalStack`].
#[derive(Clone, Debug)]
pub enum ActiveOverlay {
    Radial(RadialSession),
    Sheet(SheetSession),
    Confirm(ConfirmDialog),
}

/// Typed modal overlay controller guaranteeing zero split-brain overlay states.
#[derive(Clone, Debug, Default)]
pub struct ModalStack {
    active: Option<ActiveOverlay>,
}

impl ModalStack {
    #[inline]
    pub const fn new() -> Self {
        Self { active: None }
    }

    #[inline]
    pub const fn is_open(&self) -> bool {
        self.active.is_some()
    }

    #[inline]
    pub const fn active(&self) -> Option<&ActiveOverlay> {
        self.active.as_ref()
    }

    #[inline]
    pub fn active_mut(&mut self) -> Option<&mut ActiveOverlay> {
        self.active.as_mut()
    }

    #[inline]
    pub fn radial(&self) -> Option<&RadialSession> {
        match &self.active {
            Some(ActiveOverlay::Radial(r)) => Some(r),
            _ => None,
        }
    }

    #[inline]
    pub fn radial_mut(&mut self) -> Option<&mut RadialSession> {
        match &mut self.active {
            Some(ActiveOverlay::Radial(r)) => Some(r),
            _ => None,
        }
    }

    #[inline]
    pub fn sheet(&self) -> Option<&SheetSession> {
        match &self.active {
            Some(ActiveOverlay::Sheet(s)) => Some(s),
            _ => None,
        }
    }

    #[inline]
    pub fn confirm(&self) -> Option<&ConfirmDialog> {
        match &self.active {
            Some(ActiveOverlay::Confirm(c)) => Some(c),
            _ => None,
        }
    }

    #[inline]
    pub fn open_radial(&mut self, radial: RadialSession) {
        self.active = Some(ActiveOverlay::Radial(radial));
    }

    #[inline]
    pub fn open_sheet(&mut self, sheet: SheetSession) {
        self.active = Some(ActiveOverlay::Sheet(sheet));
    }

    #[inline]
    pub fn open_confirm(&mut self, dialog: ConfirmDialog) {
        self.active = Some(ActiveOverlay::Confirm(dialog));
    }

    #[inline]
    pub fn take_radial(&mut self) -> Option<RadialSession> {
        match self.active.take() {
            Some(ActiveOverlay::Radial(r)) => Some(r),
            other => {
                self.active = other;
                None
            }
        }
    }

    #[inline]
    pub fn take_sheet(&mut self) -> Option<SheetSession> {
        match self.active.take() {
            Some(ActiveOverlay::Sheet(s)) => Some(s),
            other => {
                self.active = other;
                None
            }
        }
    }

    #[inline]
    pub fn take_confirm(&mut self) -> Option<ConfirmDialog> {
        match self.active.take() {
            Some(ActiveOverlay::Confirm(c)) => Some(c),
            other => {
                self.active = other;
                None
            }
        }
    }

    #[inline]
    pub fn close(&mut self) -> Option<ActiveOverlay> {
        self.active.take()
    }

    /// True when the active modal is capturing text input or requires explicit
    /// confirmation, so bare `Space` must not toggle transport playback.
    #[inline]
    pub fn blocks_space_transport(&self) -> bool {
        match &self.active {
            Some(ActiveOverlay::Radial(r)) => r.is_value_entry_open(),
            Some(ActiveOverlay::Sheet(s)) => s.blocks_space_transport(),
            Some(ActiveOverlay::Confirm(_)) => true,
            None => false,
        }
    }
}
