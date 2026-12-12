//! Keyboard dispatch for overlay, performance and workspace responders.
//!
//! Ordered top-down responder chain:
//! `Confirm -> ValueEntry -> SheetTextCapture -> GlobalEmergency -> Radial -> ModalSheet -> Jam -> ActiveDeck`.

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
    ActiveDeck,
}

/// Authoritative ordered responder stack evaluated on every physical/scripted keystroke.
pub(crate) const RESPONDER_STACK: [ResponderId; 8] = [
    ResponderId::Confirm,
    ResponderId::ValueEntry,
    ResponderId::SheetTextCapture,
    ResponderId::GlobalEmergency,
    ResponderId::Radial,
    ResponderId::ModalSheet,
    ResponderId::Jam,
    ResponderId::ActiveDeck,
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
                WorkspaceMode::Normal => ResponderId::ActiveDeck,
            },
        }
    }

    /// True when the top overlay currently has an active text-entry buffer that must capture
    /// printable characters and `Ctrl+u` without leaking to deck/pie bindings.
    pub(crate) fn top_overlay_captures_text(&self) -> bool {
        match self.overlays.top() {
            Some(ActiveOverlay::Palette(_) | ActiveOverlay::Search { .. }) => true,
            Some(ActiveOverlay::Properties(sheet)) => !sheet.is_chooser(),
            Some(ActiveOverlay::Browser(b)) => b.input.searching(),
            Some(ActiveOverlay::PresetBrowser(pb)) => pb.list.searching(),
            Some(ActiveOverlay::GrooveBrowser(gb)) => gb.list.searching(),
            Some(ActiveOverlay::Picker(p)) => p.searching(),
            Some(ActiveOverlay::FileHub(h)) => h.input.searching() || h.editing_field.is_some(),
            Some(ActiveOverlay::SongProperties(sp)) => sp.title_buf.is_some(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => self.overlays.help.searching(),
            Some(ActiveOverlay::Settings) => self.overlays.settings.editing().is_some(),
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
        // A card or sheet can leave a contextual prompt behind when popped.
        // Radials restore the saved status themselves.
        if key.code == KeyCode::Esc
            && self
                .overlays
                .top()
                .is_some_and(|top| !matches!(top, ActiveOverlay::Radial(_)))
        {
            self.status.clear();
        }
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
                    self.apply_stop()
                });
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                if crate::commands::resolve_chord_binding(self.chord_context(), key)
                    .is_some_and(|binding| binding.verb == crate::commands::ChordVerb::Quit)
                {
                    if key.kind == KeyEventKind::Repeat {
                        return ResponderDecision::Consumed(Ok(Outcome::default()));
                    }
                    return ResponderDecision::Consumed(Ok(self.request_quit()));
                }
                let (norm, shifted) = crate::commands::normalize_chord_key(key);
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
        }
    }

    fn dispatch_top_modal_sheet(&mut self, key: KeyEvent) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Properties(_)) => self.handle_property_sheet(key),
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
                    && crate::commands::normalize_chord_key(key)
                        != (crate::commands::CLEAR_TEXT, false)
                {
                    return Ok(Outcome::default());
                }
                if key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_search_overlay(key)
            }
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !(self.overlays.help.searching()
                        && crate::commands::normalize_chord_key(key)
                            == (crate::commands::CLEAR_TEXT, false))
                {
                    return Ok(Outcome::default());
                }
                if !self.overlays.help.searching() && key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_help_overlay(key)
            }
            Some(ActiveOverlay::Settings) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !(self.overlays.settings.editing().is_some()
                        && crate::commands::normalize_chord_key(key)
                            == (crate::commands::CLEAR_TEXT, false))
                {
                    return Ok(Outcome::default());
                }
                if key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_settings_overlay(key)
            }
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                ..
            }) => {
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(Outcome::default());
                }
                if key.code == KeyCode::Esc {
                    return self.handle_escape();
                }
                self.handle_inspect_overlay(key)
            }
            Some(
                ActiveOverlay::Confirm(_) | ActiveOverlay::ValueInput(_) | ActiveOverlay::Radial(_),
            )
            | None => Ok(Outcome::default()),
        }
    }
}
