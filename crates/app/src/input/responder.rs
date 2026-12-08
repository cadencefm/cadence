//! Hierarchical scoped `ResponderStack` replacing `Mode` × `ActiveModal` dispatch pyramids.
//!
//! Ordered top-down responder chain:
//! `Confirm -> ValueEntry -> SheetTextCapture -> GlobalEmergency -> Radial -> ModalSheet -> Jam -> InPlaceStageEdit -> ActiveDeck -> GlobalLeader`.

use super::*;
use crate::state::{ActiveOverlay, WorkspaceMode};

/// Explicit top-down input responder stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResponderId {
    Confirm,
    ValueEntry,
    SheetTextCapture,
    GlobalEmergency,
    Radial,
    ModalSheet,
    Jam,
    InPlaceStageEdit,
    ActiveDeck,
    GlobalLeader,
}

/// Authoritative ordered responder stack evaluated on every physical/scripted keystroke.
pub(crate) const RESPONDER_STACK: [ResponderId; 10] = [
    ResponderId::Confirm,
    ResponderId::ValueEntry,
    ResponderId::SheetTextCapture,
    ResponderId::GlobalEmergency,
    ResponderId::Radial,
    ResponderId::ModalSheet,
    ResponderId::Jam,
    ResponderId::InPlaceStageEdit,
    ResponderId::ActiveDeck,
    ResponderId::GlobalLeader,
];

/// Outcome of evaluating one stage in [`RESPONDER_STACK`].
#[allow(clippy::large_enum_variant)]
pub(crate) enum ResponderDecision {
    Consumed(Result<Outcome>),
    Pass,
}

impl App {
    /// Inspect which responder currently owns primary keyboard focus.
    pub fn active_responder(&self) -> ResponderId {
        match self.overlays.top() {
            Some(ActiveOverlay::Confirm(_)) => ResponderId::Confirm,
            Some(ActiveOverlay::ValueInput(_)) => ResponderId::ValueEntry,
            Some(_) if self.top_overlay_captures_text() => ResponderId::SheetTextCapture,
            Some(ActiveOverlay::Radial(_)) => ResponderId::Radial,
            Some(_) => ResponderId::ModalSheet,
            None => match self.input.workspace_mode {
                WorkspaceMode::Jam => ResponderId::Jam,
                WorkspaceMode::Edit | WorkspaceMode::Insert => ResponderId::InPlaceStageEdit,
                WorkspaceMode::Normal => ResponderId::ActiveDeck,
            },
        }
    }

    /// True when the top overlay currently has an active text-entry buffer that must capture
    /// printable characters and `Ctrl+u` without leaking to deck/leader bindings.
    pub(crate) fn top_overlay_captures_text(&self) -> bool {
        match self.overlays.top() {
            Some(
                ActiveOverlay::Palette(_)
                | ActiveOverlay::Search { .. }
                | ActiveOverlay::Authoring { .. }
                | ActiveOverlay::Workflow { .. },
            ) => true,
            Some(ActiveOverlay::Browser(b)) => b.searching,
            Some(ActiveOverlay::PresetBrowser(pb)) => pb.list.searching,
            Some(ActiveOverlay::GrooveBrowser(gb)) => gb.list.searching,
            Some(ActiveOverlay::Picker(p)) => p.searching,
            Some(ActiveOverlay::FileHub(h)) => h.searching || h.editing_field.is_some(),
            Some(ActiveOverlay::SongProperties(sp)) => sp.title_buf.is_some(),
            Some(ActiveOverlay::Help) => self.help_ui.searching,
            Some(ActiveOverlay::Settings) => self.settings_ui.editing.is_some(),
            _ => false,
        }
    }

    pub(super) fn evaluate_responder_stack(
        &mut self,
        key: KeyEvent,
        sustain_notes: bool,
    ) -> Result<Outcome> {
        for responder in RESPONDER_STACK {
            if let ResponderDecision::Consumed(res) =
                self.try_responder(responder, key, sustain_notes)
            {
                return res;
            }
        }
        Ok(Outcome::default())
    }

    fn try_responder(
        &mut self,
        responder: ResponderId,
        key: KeyEvent,
        sustain_notes: bool,
    ) -> ResponderDecision {
        // Emergency `Home` panic stop and `Ctrl+c` universal cancel/quit preempt all responders.
        if matches!(responder, ResponderId::Confirm) {
            if key.code == KeyCode::Home {
                self.input.count = None;
                return ResponderDecision::Consumed(if key.kind == KeyEventKind::Repeat {
                    Ok(Outcome::default())
                } else {
                    self.apply(Action::Stop)
                });
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                let (norm, shifted) = crate::commands::normalize_chord_key(key);
                if !shifted && norm == KeyCode::Char('c') {
                    if key.kind == KeyEventKind::Repeat {
                        return ResponderDecision::Consumed(Ok(Outcome::default()));
                    }
                    return ResponderDecision::Consumed(
                        self.execute_chord_verb(crate::commands::ChordVerb::CancelOrQuit),
                    );
                }
            }
        }

        match responder {
            ResponderId::Confirm => {
                let Some(action) = self.overlays.confirm().cloned() else {
                    return ResponderDecision::Pass;
                };
                if key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
                {
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('n')) {
                    if key.kind != KeyEventKind::Repeat {
                        self.overlays.take_confirm();
                        self.status = "Cancelled".into();
                    }
                    return ResponderDecision::Consumed(Ok(self.release_held()));
                }
                ResponderDecision::Consumed(self.handle_confirm_overlay(action, key))
            }

            ResponderId::ValueEntry => {
                if !matches!(self.overlays.top(), Some(ActiveOverlay::ValueInput(_))) {
                    return ResponderDecision::Pass;
                }
                ResponderDecision::Consumed(self.handle_value_input(key))
            }

            ResponderId::SheetTextCapture => {
                if !self.top_overlay_captures_text() {
                    return ResponderDecision::Pass;
                }
                if key.modifiers.contains(KeyModifiers::ALT) {
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                // Allow global chords valid for this overlay (e.g. `Ctrl+Shift+J` in preview browsers).
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    let ctx = self.chord_context();
                    if let Some(binding) = crate::commands::resolve_chord_binding(ctx, key) {
                        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
                            return ResponderDecision::Consumed(Ok(Outcome::default()));
                        }
                        return ResponderDecision::Consumed(self.execute_chord_verb(binding.verb));
                    }
                }
                ResponderDecision::Consumed(self.dispatch_top_modal_sheet(key))
            }

            ResponderId::GlobalEmergency => {
                // 1. Pending lane-layer second-stroke performance dispatch when no modal blocks it.
                if self.overlays.is_empty()
                    || self
                        .overlays
                        .radial()
                        .and_then(|r| r.leader())
                        .is_some_and(|l| l == crate::radial::RadialLeader::Stage)
                {
                    if let Some(lane) = self.input.lane_layer.take() {
                        if let Some(result) = self.lane_layer_key(lane, key) {
                            return ResponderDecision::Consumed(result);
                        }
                    }
                } else {
                    self.input.lane_layer = None;
                }

                // 2. Global `Ctrl` / `Ctrl+Shift` chords allowed in the current chord context.
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    let ctx = self.chord_context();
                    if let Some(binding) = crate::commands::resolve_chord_binding(ctx, key) {
                        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
                            return ResponderDecision::Consumed(Ok(Outcome::default()));
                        }
                        return ResponderDecision::Consumed(self.execute_chord_verb(binding.verb));
                    }
                }
                ResponderDecision::Pass
            }

            ResponderId::Radial => {
                if !matches!(self.overlays.top(), Some(ActiveOverlay::Radial(_))) {
                    return ResponderDecision::Pass;
                }
                ResponderDecision::Consumed(self.handle_radial_key(key))
            }

            ResponderId::ModalSheet => {
                if self.overlays.is_empty() {
                    return ResponderDecision::Pass;
                }
                if key.modifiers.contains(KeyModifiers::ALT) {
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                ResponderDecision::Consumed(self.dispatch_top_modal_sheet(key))
            }

            ResponderId::Jam => {
                // When no overlay is open, `Alt+<key>` activates the live performance layer
                // across all workspace modes (`Normal`, `Edit`, `Insert`, `Jam`), and unbound
                // `Ctrl+<key>` chords are swallowed cleanly before reaching bare deck keys.
                if key.modifiers.contains(KeyModifiers::ALT) {
                    return ResponderDecision::Consumed(
                        self.handle_alt(key)
                            .unwrap_or_else(|| Ok(Outcome::default())),
                    );
                }
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                if self.input.workspace_mode != WorkspaceMode::Jam {
                    return ResponderDecision::Pass;
                }
                ResponderDecision::Consumed(self.handle_jam(key, sustain_notes))
            }

            ResponderId::InPlaceStageEdit => match self.input.workspace_mode {
                WorkspaceMode::Edit => {
                    if key.code == KeyCode::Esc {
                        return ResponderDecision::Consumed(self.handle_escape());
                    }
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && matches!(key.code, KeyCode::Char('?' | ':'))
                    {
                        return ResponderDecision::Pass;
                    }
                    ResponderDecision::Consumed(self.handle_edit_key(key))
                }
                WorkspaceMode::Insert => {
                    if key.code == KeyCode::Esc {
                        return ResponderDecision::Consumed(self.handle_escape());
                    }
                    ResponderDecision::Consumed(self.handle_insert(key))
                }
                WorkspaceMode::Normal | WorkspaceMode::Jam => ResponderDecision::Pass,
            },

            ResponderId::ActiveDeck => {
                if self.input.workspace_mode != WorkspaceMode::Normal {
                    return ResponderDecision::Pass;
                }
                if key.code == KeyCode::Esc {
                    return ResponderDecision::Consumed(self.handle_escape());
                }
                ResponderDecision::Consumed(self.handle_normal_key(key))
            }

            ResponderId::GlobalLeader => {
                if key.kind == KeyEventKind::Repeat
                    || key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                {
                    return ResponderDecision::Pass;
                }
                match key.code {
                    KeyCode::Char('?') => {
                        self.open_help_overlay();
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char(':') => {
                        self.open_palette(String::new());
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char(';') => {
                        ResponderDecision::Consumed(self.open_radial_from_focus())
                    }
                    KeyCode::Char('g') => {
                        self.open_leader_radial(crate::RadialLeader::Go);
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char('t') => {
                        self.open_leader_radial(crate::RadialLeader::Transport);
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char('z') => {
                        self.open_leader_radial(crate::RadialLeader::Window);
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    _ => ResponderDecision::Pass,
                }
            }
        }
    }

    fn dispatch_top_modal_sheet(&mut self, key: KeyEvent) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Create { .. }) => self.handle_create(key),
            Some(ActiveOverlay::Workflow { .. }) => self.handle_workflow(key),
            Some(ActiveOverlay::Authoring { .. }) => self.handle_authoring(key),
            Some(ActiveOverlay::Browser(_)) => self.handle_browser(key),
            Some(ActiveOverlay::PresetBrowser(_)) => self.handle_preset_browser(key),
            Some(ActiveOverlay::GrooveBrowser(_)) => self.handle_groove_browser(key),
            Some(ActiveOverlay::SongProperties(_)) => self.handle_song_properties(key),
            Some(ActiveOverlay::Palette(_)) => self.handle_palette(key),
            Some(ActiveOverlay::FileHub(_)) => self.handle_file_hub(key),
            Some(ActiveOverlay::Picker(_)) => self.handle_picker(key),
            Some(ActiveOverlay::ArrangementInspect) => self.handle_arrangement_inspection(key),
            Some(ActiveOverlay::Search { .. }) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && crate::commands::normalize_chord_key(key) != (KeyCode::Char('u'), false)
                {
                    return Ok(Outcome::default());
                }
                if key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_search_overlay(key)
            }
            Some(ActiveOverlay::Help) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !(self.help_ui.searching
                        && crate::commands::normalize_chord_key(key) == (KeyCode::Char('u'), false))
                {
                    return Ok(Outcome::default());
                }
                if !self.help_ui.searching && key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_help_overlay(key)
            }
            Some(ActiveOverlay::Settings) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !(self.settings_ui.editing.is_some()
                        && crate::commands::normalize_chord_key(key) == (KeyCode::Char('u'), false))
                {
                    return Ok(Outcome::default());
                }
                if self.settings_ui.editing.is_none() && key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_settings_overlay(key)
            }
            Some(ActiveOverlay::Inspect | ActiveOverlay::Assets) => {
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(Outcome::default());
                }
                if key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_inspect_overlay(key)
            }
            Some(ActiveOverlay::Tutorial) => {
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(Outcome::default());
                }
                if key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_tutorial_overlay(key)
            }
            Some(
                ActiveOverlay::Confirm(_) | ActiveOverlay::ValueInput(_) | ActiveOverlay::Radial(_),
            )
            | None => Ok(Outcome::default()),
        }
    }
}
