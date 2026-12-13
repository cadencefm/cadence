//! Keyboard routing resolves the active responder once per event.
use super::*;
use crate::state::{ActiveOverlay, WorkspaceMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResponderId {
    Confirm,
    ValueEntry,
    SheetTextCapture,
    Radial,
    ModalSheet,
    Jam,
    ActiveDeck,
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

impl crate::Editor {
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
            Some(ActiveOverlay::SongProperties(sp)) => sp.editing_title(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => self.overlays().help().searching(),
            Some(ActiveOverlay::Settings) => self.overlays().settings().editing().is_some(),
            _ => false,
        }
    }

    pub(crate) fn chord_context(&self) -> crate::commands::ChordContext {
        use crate::commands::ChordContext;
        match self.overlays().top() {
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => ChordContext::Help,
            Some(ActiveOverlay::Settings) => ChordContext::Settings,
            Some(ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_)) => {
                ChordContext::PreviewBrowser
            }
            Some(ActiveOverlay::SongProperties(sp)) if !sp.editing_title() => {
                ChordContext::SongProperties
            }
            Some(_) => ChordContext::Other,
            None => match self.input().mode() {
                WorkspaceMode::Normal => ChordContext::Workspace,
                WorkspaceMode::Jam => ChordContext::Jam,
            },
        }
    }

    pub(crate) fn bindings(&self, project: &Project, capture: &CaptureSession) -> Bindings {
        let scope = self.normal_scope(project, capture.devices().tab);
        let chord = self.chord_context();
        let bloom = self.workspace().bloom().mode().filter(|_| {
            chord == commands::ChordContext::Workspace
                && scope == commands::NormalScope::PatternNotes
        });
        Bindings {
            responder: self.active_responder(),
            authoring: self.overlays().properties().is_some(),
            name: self.mode_name(bloom.is_some()),
            scope,
            chord,
            bloom,
            learning: capture.midi().learn_target().is_some(),
        }
    }
}

/// The effective input scopes for the current event or frame.
#[derive(Copy, Clone)]
pub struct Bindings {
    responder: ResponderId,
    authoring: bool,
    name: &'static str,
    pub(crate) scope: commands::NormalScope,
    pub(crate) chord: commands::ChordContext,
    pub(crate) bloom: Option<commands::BloomMode>,
    pub(crate) learning: bool,
}

impl Bindings {
    pub fn editing_value(self) -> bool {
        self.responder == ResponderId::ValueEntry
    }
    pub fn confirming(self) -> bool {
        self.responder == ResponderId::Confirm
    }
    pub fn jamming(self) -> bool {
        self.responder == ResponderId::Jam
    }
    pub fn authoring(self) -> bool {
        self.authoring
    }

    pub fn mode_name(self) -> &'static str {
        self.name
    }
    pub fn responder(self) -> ResponderId {
        self.responder
    }
    pub fn composing(self) -> bool {
        self.bloom.is_some()
    }

    pub(crate) fn studio_binding(
        self,
        key: KeyEvent,
    ) -> Option<&'static commands::ScopedBinding<commands::NormalSpec, commands::NormalVerb>> {
        if key
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
            || self.responder != ResponderId::ActiveDeck
            || commands::unlearns_midi(self.learning, key)
            || self.bloom.is_some_and(|mode| mode.action(key).is_some())
        {
            return None;
        }
        commands::resolve_normal_binding(self.scope, key)
    }

    /// Native pointer capture is eligible only if the active keyboard mapping
    /// would open a pie for this key.
    pub fn workspace_pie_for_key(&self, pie_char: char) -> Option<PieBinding> {
        use crate::commands::NormalVerb;
        let key = pie_char.to_ascii_lowercase();
        let binding = self.studio_binding(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE))?;
        let leader = match binding.verb {
            NormalVerb::OpenTargetPie => None,
            NormalVerb::OpenLeader(leader) => Some(leader),
            _ => return None,
        };
        Some(PieBinding { key, leader })
    }
}
