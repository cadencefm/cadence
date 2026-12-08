//! Hierarchical scoped `ResponderStack` replacing modal `Mode` × `ActiveModal` dispatch.
//!
//! Ordered top-down responder chain:
//! `Confirm -> ValueEntry -> SheetTextCapture -> GlobalEmergency -> Radial -> ModalSheet -> Jam -> StepInsert -> ActiveDeck -> GlobalLeader`.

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
    StepInsert,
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
    ResponderId::StepInsert,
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
                WorkspaceMode::Insert => ResponderId::StepInsert,
                WorkspaceMode::Normal => ResponderId::ActiveDeck,
            },
        }
    }

    /// True when the top overlay currently has an active text-entry buffer that must capture
    /// printable characters and `Ctrl+u` without leaking to deck/pie bindings.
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

    /// True when pressing a left-hand Pie key (`Q`, `G`, `T`, `Z`, `V`) in the GUI should bloom
    /// a cursor-anchored Marking-Menu Pie immediately (`0ms`) instead of typing into an overlay
    /// or `Phrase Bloom` halo.
    pub fn can_open_workspace_pie_key(&self, pie_char: char) -> bool {
        let lower = pie_char.to_ascii_lowercase();
        if !matches!(lower, 'q' | 'g' | 't' | 'z' | 'v') {
            return false;
        }
        if !self.overlays.is_empty() {
            return false;
        }
        if self.input.workspace_mode != WorkspaceMode::Normal {
            return false;
        }
        if self.is_compose_halo_active() && matches!(lower, 'g' | 't' | 'z') {
            // In `Phrase Bloom` Compose Halo, `T`/`G` are Oct ↑/↓ and `Z` cycles chord voicing,
            // while `Q` (Context Pie) and `V` (Lens Pie) remain active!
            return false;
        }
        true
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
        // Emergency `Home` panic stop and `Cmd/Ctrl+Q` universal quit preempt all responders.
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
                if norm == KeyCode::Char('q') {
                    if key.kind == KeyEventKind::Repeat {
                        return ResponderDecision::Consumed(Ok(Outcome::default()));
                    }
                    return ResponderDecision::Consumed(Ok(self.request_quit()));
                }
                if !shifted && norm == KeyCode::Char('c') && !self.overlays.is_empty() {
                    if key.kind == KeyEventKind::Repeat {
                        return ResponderDecision::Consumed(Ok(Outcome::default()));
                    }
                    return ResponderDecision::Consumed(self.dismiss_active_overlay());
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

                // 2. Global CUA `Cmd/Ctrl` & `Cmd/Ctrl+Shift` chords allowed in the current context.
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
                if key.modifiers.contains(KeyModifiers::ALT) {
                    return ResponderDecision::Consumed(
                        self.handle_alt(key)
                            .unwrap_or_else(|| Ok(Outcome::default())),
                    );
                }
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    if self.input.workspace_mode == WorkspaceMode::Jam
                        && matches!(key.code, KeyCode::Char('c' | 'C'))
                        && key.kind != KeyEventKind::Repeat
                    {
                        return ResponderDecision::Consumed(Ok(self.leave_jam()));
                    }
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                if self.input.workspace_mode != WorkspaceMode::Jam {
                    return ResponderDecision::Pass;
                }
                ResponderDecision::Consumed(self.handle_jam(key, sustain_notes))
            }

            ResponderId::StepInsert => {
                if self.input.workspace_mode != WorkspaceMode::Insert {
                    return ResponderDecision::Pass;
                }
                if key.code == KeyCode::Esc {
                    return ResponderDecision::Consumed(self.handle_escape());
                }
                ResponderDecision::Consumed(self.handle_insert(key))
            }

            ResponderId::ActiveDeck => {
                if self.input.workspace_mode != WorkspaceMode::Normal {
                    return ResponderDecision::Pass;
                }
                if key.code == KeyCode::Esc {
                    return ResponderDecision::Consumed(self.handle_escape());
                }
                if let Some(res) = self.handle_phrase_bloom_key(key) {
                    return ResponderDecision::Consumed(res);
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
                    KeyCode::Char('`' | ':') => {
                        self.open_palette(String::new());
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char('q' | 'Q') => {
                        ResponderDecision::Consumed(self.open_radial_from_focus())
                    }
                    KeyCode::Char('g' | 'G') => {
                        self.open_leader_radial(crate::RadialLeader::Go);
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char('t' | 'T') => {
                        self.open_leader_radial(crate::RadialLeader::Transport);
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char('z' | 'Z') => {
                        self.open_leader_radial(crate::RadialLeader::Window);
                        ResponderDecision::Consumed(Ok(Outcome::default()))
                    }
                    KeyCode::Char('v' | 'V') => {
                        self.open_leader_radial(crate::RadialLeader::Lens);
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
