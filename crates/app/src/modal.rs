//! Typed modal overlay stack (`ModalStack`, `ActiveOverlay`, `ConfirmDialog`)
//! guaranteeing at most one active top overlay while preserving any underlying
//! `SheetSession` across a temporary dirty-state `ConfirmDialog`.

use crate::radial::RadialSession;
use crate::sheet::SheetSession;
use std::path::{Path, PathBuf};

/// Destructive session operation guarded by [`ConfirmDialog`] when `App::dirty()` is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    Quit,
    NewProject { title: Option<String> },
    LoadProject { path: PathBuf },
    ImportExternal { path: PathBuf },
    LoadTake { path: PathBuf },
}

/// Typed pointer button identifiers for [`ConfirmDialog`] actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfirmButton {
    Cancel,
    Accept,
    SaveAndContinue,
}

impl ConfirmButton {
    /// Map legacy `HitTarget::ConfirmAction(u8)` indices (`0` = Cancel, `1` = Accept, `2` = Save & Continue).
    #[inline]
    pub const fn from_hit_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Cancel),
            1 => Some(Self::Accept),
            2 => Some(Self::SaveAndContinue),
            _ => None,
        }
    }
}

/// Button label shown on dirty-state confirmation modals offering an atomic save before continuing.
pub const SAVE_AND_CONTINUE_LABEL: &str = "Save & Continue [s]";

fn display_file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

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
                    display_file_name(path)
                ),
                "Open [y / Enter]".into(),
            ),
            ConfirmAction::ImportExternal { path } => (
                "Unsaved Changes".into(),
                format!(
                    "Import '{}' and discard unsaved project changes?",
                    display_file_name(path)
                ),
                "Import [y / Enter]".into(),
            ),
            ConfirmAction::LoadTake { path } => (
                "Unsaved Changes".into(),
                format!(
                    "Load take '{}' and discard unsaved project changes?",
                    display_file_name(path)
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
    /// Underlying `SheetSession` (e.g. `FileHub` or `TakeJournal`) suspended while
    /// a dirty-state `ConfirmDialog` is active so cancelling returns cleanly to the sheet.
    suspended_sheet: Option<SheetSession>,
}

impl ModalStack {
    #[inline]
    pub const fn new() -> Self {
        Self {
            active: None,
            suspended_sheet: None,
        }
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
        self.suspended_sheet = None;
        self.active = Some(ActiveOverlay::Radial(radial));
    }

    #[inline]
    pub fn open_sheet(&mut self, sheet: SheetSession) {
        self.suspended_sheet = None;
        self.active = Some(ActiveOverlay::Sheet(sheet));
    }

    /// Open a [`ConfirmDialog`], suspending any currently open [`SheetSession`] so
    /// [`Self::cancel_confirm`] restores it if the user cancels.
    #[inline]
    pub fn open_confirm(&mut self, dialog: ConfirmDialog) {
        if let Some(ActiveOverlay::Sheet(s)) = self.active.take() {
            self.suspended_sheet = Some(s);
        }
        self.active = Some(ActiveOverlay::Confirm(dialog));
    }

    #[inline]
    pub fn discard_suspended_sheet(&mut self) {
        self.suspended_sheet = None;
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

    /// Accept/consume the active [`ConfirmDialog`] and discard any suspended sheet.
    #[inline]
    pub fn take_confirm(&mut self) -> Option<ConfirmDialog> {
        match self.active.take() {
            Some(ActiveOverlay::Confirm(c)) => {
                self.suspended_sheet = None;
                Some(c)
            }
            other => {
                self.active = other;
                None
            }
        }
    }

    /// Cancel the active [`ConfirmDialog`] and restore any suspended [`SheetSession`].
    #[inline]
    pub fn cancel_confirm(&mut self) -> Option<ConfirmDialog> {
        match self.active.take() {
            Some(ActiveOverlay::Confirm(c)) => {
                self.active = self.suspended_sheet.take().map(ActiveOverlay::Sheet);
                Some(c)
            }
            other => {
                self.active = other;
                None
            }
        }
    }

    #[inline]
    pub fn close(&mut self) -> Option<ActiveOverlay> {
        self.suspended_sheet = None;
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
