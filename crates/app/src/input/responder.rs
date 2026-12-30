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

/// A key press resolved by the active Studio responder. The physical key
/// identifies the corresponding release, while the leader determines the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PieBinding {
    key: char,
    leader: Option<RadialLeader>,
}

impl PieBinding {
    pub fn key(self) -> char {
        self.key
    }
    pub fn leader(self) -> Option<RadialLeader> {
        self.leader
    }
}

impl App {
    /// Inspect which responder currently owns primary keyboard focus.
    pub fn active_responder(&self) -> ResponderId {
        match self.overlays().top() {
            Some(ActiveOverlay::Confirm(_)) => ResponderId::Confirm,
            Some(ActiveOverlay::ValueInput(_)) => ResponderId::ValueEntry,
            Some(_) if self.top_overlay_captures_text() => ResponderId::SheetTextCapture,
            Some(ActiveOverlay::Radial(_)) => ResponderId::Radial,
            Some(_) => ResponderId::ModalSheet,
            None => match self.input().mode() {
                WorkspaceMode::Jam => ResponderId::Jam,
                WorkspaceMode::Normal => ResponderId::ActiveDeck,
            },
        }
    }

    /// True when the top overlay currently has an active text-entry buffer that must capture
    /// printable characters and `Ctrl+u` without leaking to deck/pie bindings.
    pub(crate) fn top_overlay_captures_text(&self) -> bool {
        match self.overlays().top() {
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
            }) => self.overlays().help().searching(),
            Some(ActiveOverlay::Settings) => self.overlays().settings().editing().is_some(),
            _ => false,
        }
    }

    /// Native pointer capture is eligible only if the active keyboard mapping
    /// would open a pie for this key.
    pub fn workspace_pie_for_key(&self, pie_char: char) -> Option<PieBinding> {
        use crate::commands::{CommandIntent, NormalVerb};
        let key = pie_char.to_ascii_lowercase();
        let command =
            self.resolve_workspace_intent(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE))?;
        let leader = match command {
            CommandIntent::Normal(NormalVerb::OpenTargetPie) => None,
            CommandIntent::Normal(NormalVerb::OpenLeader(leader)) => Some(leader),
            _ => return None,
        };
        Some(PieBinding { key, leader })
    }

    pub(super) fn evaluate_responder_stack(
        &mut self,
        key: KeyEvent,
        sustain_notes: bool,
    ) -> Result<Outcome> {
        if key.code == crate::commands::dialog::CANCEL {
            let owners = self.owners();
            if let Some(overlay) = owners.overlays.top() {
                owners.feedback.dismissing(overlay);
            }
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
                if !shifted && norm == KeyCode::Char('c') && !self.overlays().is_empty() {
                    if key.kind == KeyEventKind::Repeat {
                        return ResponderDecision::Consumed(Ok(Outcome::default()));
                    }
                    return ResponderDecision::Consumed(self.dismiss_active_overlay());
                }
            }
        }

        match responder {
            ResponderId::Confirm => {
                if self.overlays().confirm().is_none() {
                    return ResponderDecision::Pass;
                }
                if key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
                {
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                if matches!(
                    key.code,
                    crate::commands::dialog::CANCEL | KeyCode::Char('n')
                ) {
                    if key.kind != KeyEventKind::Repeat {
                        self.overlays_mut().take_confirm();
                        self.set_status("Cancelled");
                    }
                    return ResponderDecision::Consumed(Ok(self.release_held()));
                }
                ResponderDecision::Consumed(self.handle_confirm_overlay(key))
            }

            ResponderId::ValueEntry => {
                if !matches!(self.overlays().top(), Some(ActiveOverlay::ValueInput(_))) {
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
                if self.overlays().is_empty()
                    || self
                        .overlays()
                        .radial()
                        .and_then(|r| r.leader())
                        .is_some_and(|l| l == crate::radial::RadialLeader::Stage)
                {
                    if let Some(lane) = self.input_mut().take_lane_layer() {
                        if let Some(result) = self.lane_layer_key(lane, key) {
                            return ResponderDecision::Consumed(result);
                        }
                    }
                } else {
                    self.input_mut().take_lane_layer();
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

                // 3. Pause & Fade reaches past every open panel, whose own `Space` may play.
                if !self.overlays().is_empty()
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
                {
                    let binding = crate::commands::resolve_normal_binding(self.normal_scope(), key)
                        .filter(|b| b.verb == crate::commands::NormalVerb::PauseAndFade);
                    if let Some(binding) = binding {
                        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
                            return ResponderDecision::Consumed(Ok(Outcome::default()));
                        }
                        return ResponderDecision::Consumed(self.pause_and_fade());
                    }
                }
                ResponderDecision::Pass
            }

            ResponderId::Radial => {
                if !matches!(self.overlays().top(), Some(ActiveOverlay::Radial(_))) {
                    return ResponderDecision::Pass;
                }
                ResponderDecision::Consumed(self.handle_radial_key(key))
            }

            ResponderId::ModalSheet => {
                if self.overlays().is_empty() {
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
                    if self.input().mode() == WorkspaceMode::Jam
                        && matches!(key.code, KeyCode::Char('c' | 'C'))
                        && key.kind != KeyEventKind::Repeat
                    {
                        return ResponderDecision::Consumed(Ok(self.leave_jam()));
                    }
                    return ResponderDecision::Consumed(Ok(Outcome::default()));
                }
                if self.input().mode() != WorkspaceMode::Jam {
                    return ResponderDecision::Pass;
                }
                ResponderDecision::Consumed(self.handle_jam(key, sustain_notes))
            }

            ResponderId::ActiveDeck => {
                if self.input().mode() != WorkspaceMode::Normal {
                    return ResponderDecision::Pass;
                }
                if key.code == crate::commands::dialog::CANCEL {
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
        match self.overlays().top() {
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
                if key.code == crate::commands::dialog::CANCEL {
                    return self.handle_escape();
                }
                self.handle_search_overlay(key)
            }
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !(self.overlays().help().searching()
                        && crate::commands::normalize_chord_key(key)
                            == (crate::commands::CLEAR_TEXT, false))
                {
                    return Ok(Outcome::default());
                }
                if !self.overlays().help().searching()
                    && key.code == crate::commands::dialog::CANCEL
                {
                    return self.handle_escape();
                }
                self.handle_help_overlay(key)
            }
            Some(ActiveOverlay::Settings) => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !(self.overlays().settings().editing().is_some()
                        && crate::commands::normalize_chord_key(key)
                            == (crate::commands::CLEAR_TEXT, false))
                {
                    return Ok(Outcome::default());
                }
                if key.code == crate::commands::dialog::CANCEL {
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
                if key.code == crate::commands::dialog::CANCEL {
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
