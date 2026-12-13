//! Shortcut labels are projections of effective bindings and tagged radial paths.
//! The palette describes its calling context. Help documents Studio and names
//! the separate contexts that intercept keys, such as Settings and Phrase Bloom.
use super::bindings::{self, CHORD_BINDINGS, NORMAL_BINDINGS};
use super::{
    resolve_chord_binding, resolve_normal_binding, resolve_scoped_binding, BindingScope,
    BloomAction, BloomMode, ChordContext, ChordMod, ConfirmVerb, FileHubExportVerb,
    FileHubSaveVerb, HelpVerb, InspectVerb, NormalScope, NormalVerb, OverlaySubMode, PropertyVerb,
    ScopedBinding, SettingsVerb, StudioCommand, TransportCommand,
};
use crate::{
    format_key_stroke, FileHubTab, KeyCode, KeyEvent, KeyModifiers, RadialCommand, RadialLeader,
    RadialPetal, RadialPetalKind,
};

use crate::state::{ActiveOverlay, OverlayCard};

/// A snapshot contains only the shortcut context and already-resolved radial paths.
/// Looking up a hint on it never calls into command construction or the renderer.
pub(crate) struct ShortcutIndex {
    studio: Option<NormalScope>,
    context: ChordContext,
    save_as: StudioCommand,
    bloom: Option<BloomMode>,
    modal: Option<Sheet>,
    pub(super) browser: Option<super::browser::BrowserScope>,
    learning: bool,
    radial: Vec<(RadialCommand, String)>,
}

#[derive(Clone, Copy)]
enum Sheet {
    Confirm(crate::confirmation::Choices),
    Help,
    Inspector(OverlayCard),
    Settings,
    SongProperties(OverlaySubMode),
    Save,
    Export(OverlaySubMode),
}

impl super::CommandView<'_> {
    pub(crate) fn binding_hints(&self) -> ShortcutIndex {
        let context = self.bindings.chord;
        let modal = if self.editor.top_overlay_captures_text() {
            None
        } else {
            match self.editor.overlays().top() {
                Some(ActiveOverlay::Confirm(_)) => self
                    .editor
                    .overlays()
                    .confirm_choices(self.playback.document(), self.playback.takes())
                    .map(Sheet::Confirm),
                Some(ActiveOverlay::Card {
                    kind: OverlayCard::Help,
                    ..
                }) => Some(Sheet::Help),
                Some(ActiveOverlay::Card { kind, .. }) => Some(Sheet::Inspector(*kind)),
                Some(ActiveOverlay::Settings) => Some(Sheet::Settings),
                Some(ActiveOverlay::SongProperties(_)) => {
                    Some(Sheet::SongProperties(OverlaySubMode::Browse))
                }
                Some(ActiveOverlay::FileHub(hub)) => match hub.tab {
                    FileHubTab::Save => Some(Sheet::Save),
                    FileHubTab::Export => Some(Sheet::Export(if hub.editing_export {
                        OverlaySubMode::Edit
                    } else {
                        OverlaySubMode::Browse
                    })),
                    FileHubTab::Quick | FileHubTab::Import | FileHubTab::Browse => None,
                },
                _ => None,
            }
        };
        ShortcutIndex {
            studio: (context == ChordContext::Workspace).then_some(self.bindings.scope),
            context,
            save_as: self.editor.save_as_command(self.capture.devices().tab),
            bloom: self.bindings.bloom,
            modal,
            browser: super::browser::BrowserScope::active(self),
            learning: self.bindings.learning,
            radial: Vec::new(),
        }
    }

    pub(crate) fn shortcut_hint<V: ShortcutHint>(&self, verb: V) -> Option<String> {
        if V::ROUTES {
            self.palette_shortcuts().hint(verb)
        } else {
            self.binding_hints().hint(verb)
        }
    }

    pub(crate) fn palette_shortcuts(&self) -> ShortcutIndex {
        let mut index = self.binding_hints();
        if index.studio.is_some() {
            index.add_leaders(&self.menu());
            index.add_ring(NormalVerb::OpenLeader(crate::RadialLeader::Lens), || {
                self.menu().build_leader_radial_ring(RadialLeader::Lens)
            });
            index.add_ring(NormalVerb::OpenTargetPie, || {
                self.menu()
                    .build_radial_ring(self.menu().radial_target_from_focus())
            });
        }
        index
    }

    /// Help is the reference for Studio even when opened from a different responder.
    pub(crate) fn studio_shortcuts(&self) -> ShortcutIndex {
        let mut index = ShortcutIndex {
            studio: Some(self.bindings.scope),
            context: ChordContext::Workspace,
            save_as: self.editor.save_as_command(self.capture.devices().tab),
            bloom: None,
            modal: None,
            browser: None,
            learning: false,
            radial: Vec::new(),
        };
        index.add_leaders(&self.menu());
        index
    }
}

pub(crate) fn clear_text_hint() -> String {
    key_label(bindings::CLEAR_TEXT, KeyModifiers::CONTROL)
}
pub(crate) fn commit_entry_hint() -> String {
    key_label(bindings::COMMIT_ENTRY, KeyModifiers::CONTROL)
}

pub(crate) trait ShortcutHint {
    const ROUTES: bool = false;
    fn lookup(self, index: &ShortcutIndex) -> Option<String>;
}

impl ShortcutHint for super::TargetVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        index.key(NormalVerb::Target(self))
    }
}

impl ShortcutHint for NormalVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        index.key(self)
    }
}

impl ShortcutHint for RadialCommand {
    const ROUTES: bool = true;
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        index.path(self).map(str::to_owned)
    }
}

impl ShortcutHint for TransportCommand {
    const ROUTES: bool = true;
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        index.hint(RadialCommand::Studio(StudioCommand::Transport(self)))
    }
}

impl ShortcutHint for StudioCommand {
    const ROUTES: bool = true;
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let (direct, radial) = index.routes(self);
        direct.or_else(|| radial.map(str::to_owned))
    }
}

impl ShortcutHint for SettingsVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let Sheet::Settings = index.modal? else {
            return None;
        };
        modal_hint(bindings::SETTINGS_BINDINGS, OverlaySubMode::Browse, self)
    }
}

impl ShortcutHint for HelpVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let Sheet::Help = index.modal? else {
            return None;
        };
        modal_hint(bindings::HELP_BINDINGS, (), self)
    }
}

impl ShortcutHint for ConfirmVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let Sheet::Confirm(choices) = index.modal? else {
            return None;
        };
        choices.label(self)?;
        modal_hint(bindings::CONFIRM_BINDINGS, (), self)
    }
}

impl ShortcutHint for InspectVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let Sheet::Inspector(kind) = index.modal? else {
            return None;
        };
        if self == Self::ReloadSamples && kind != OverlayCard::Assets {
            return None;
        }
        modal_hint(bindings::INSPECT_BINDINGS, (), self)
    }
}

impl ShortcutHint for PropertyVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let mode = match index.modal? {
            Sheet::Settings => OverlaySubMode::Browse,
            Sheet::SongProperties(mode) => mode,
            _ => return None,
        };
        modal_hint(bindings::PROPERTY_BINDINGS, mode, self)
    }
}

impl ShortcutHint for FileHubSaveVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let Sheet::Save = index.modal? else {
            return None;
        };
        modal_hint(bindings::FILE_HUB_SAVE_BINDINGS, (), self)
    }
}

impl ShortcutHint for FileHubExportVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        let Sheet::Export(mode) = index.modal? else {
            return None;
        };
        modal_hint(bindings::FILE_HUB_EXPORT_BINDINGS, mode, self)
    }
}

pub(super) fn key_label(key: KeyCode, mut mods: KeyModifiers) -> String {
    let key = match key {
        KeyCode::Char(' ') if mods.is_empty() => return "Space".to_owned(),
        KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) => {
            KeyCode::Char(c.to_ascii_uppercase())
        }
        KeyCode::BackTab => {
            mods |= KeyModifiers::SHIFT;
            KeyCode::Tab
        }
        key => key,
    };
    let label = format_key_stroke(key, mods);
    #[cfg(target_os = "macos")]
    if let Some(rest) = label.strip_prefix("Ctrl+") {
        return format!("Cmd+{rest}");
    }
    label
}

pub(super) fn modal_hint<S: BindingScope, V: Copy + Eq>(
    table: &'static [ScopedBinding<S, V>],
    scope: S::Context,
    verb: V,
) -> Option<String> {
    table
        .iter()
        .find(|b| {
            b.verb == verb
                && resolve_scoped_binding(table, scope, b.key).is_some_and(|v| v.verb == verb)
        })
        .map(|b| key_label(b.key, KeyModifiers::NONE))
}

pub(super) fn chords(context: ChordContext, verb: StudioCommand) -> impl Iterator<Item = String> {
    CHORD_BINDINGS
        .iter()
        .filter(move |b| b.verb == verb)
        .filter_map(move |b| {
            let mut mods = KeyModifiers::CONTROL;
            if b.scope.modifier == ChordMod::CtrlShift {
                mods |= KeyModifiers::SHIFT;
            }
            let binding = resolve_chord_binding(context, KeyEvent::new(b.key, mods))?;
            (binding.verb == verb).then(|| key_label(b.key, mods))
        })
}

impl ShortcutIndex {
    pub(super) fn keys(&self, verb: NormalVerb) -> impl Iterator<Item = String> + '_ {
        NORMAL_BINDINGS
            .iter()
            .filter(move |b| b.verb == verb)
            .filter_map(move |b| {
                let mods = if b.scope.shifted {
                    KeyModifiers::SHIFT
                } else {
                    KeyModifiers::NONE
                };
                let key = KeyEvent::new(b.key, mods);
                if self.bloom.is_some_and(|mode| mode.action(key).is_some())
                    || bindings::unlearns_midi(self.learning, key)
                {
                    return None;
                }
                let binding = resolve_normal_binding(self.studio?, key)?;
                (binding.verb == verb).then(|| key_label(b.key, mods))
            })
    }

    pub(crate) fn key(&self, verb: NormalVerb) -> Option<String> {
        use super::performance::JamVerb as Jam;
        if self.context == ChordContext::Jam {
            let command = match verb {
                NormalVerb::Studio(StudioCommand::PlayOrStopPreview) => Jam::Play,
                NormalVerb::Studio(StudioCommand::ToggleLoop) => Jam::ToggleLoop,
                NormalVerb::Studio(StudioCommand::HELP) => Jam::Help,
                NormalVerb::Studio(StudioCommand::OpenPalette) => Jam::Palette,
                _ => return None,
            };
            return Some(command.label());
        }
        self.keys(verb).next()
    }

    pub(crate) fn chord(&self, verb: StudioCommand) -> Option<String> {
        chords(self.context, verb).next()
    }

    pub(crate) fn hint(&self, verb: impl ShortcutHint) -> Option<String> {
        verb.lookup(self)
    }

    fn add_leaders(&mut self, menu: &crate::radial::Menu<'_>) {
        for leader in [
            RadialLeader::Go,
            RadialLeader::Transport,
            RadialLeader::Window,
        ] {
            self.add_ring(NormalVerb::OpenLeader(leader), || {
                menu.build_leader_radial_ring(leader)
            });
        }
    }

    fn add_ring(&mut self, verb: NormalVerb, build: impl FnOnce() -> crate::RadialRing) {
        if let Some(key) = self.key(verb) {
            self.add(&key, build().petals);
        }
    }

    fn canonical_radial(command: RadialCommand) -> RadialCommand {
        match command {
            RadialCommand::Studio(StudioCommand::Transport(TransportCommand::SetTakeArmed(_))) => {
                RadialCommand::Studio(StudioCommand::Transport(TransportCommand::ToggleTakeArmed))
            }
            other => other,
        }
    }

    pub(super) fn path(&self, command: RadialCommand) -> Option<&str> {
        let target = Self::canonical_radial(command);
        self.radial
            .iter()
            .find(|(c, _)| *c == target)
            .map(|(_, path)| path.as_str())
    }

    fn add(&mut self, prefix: &str, petals: Vec<RadialPetal>) {
        for petal in petals {
            let Some(tag) = petal.tag else { continue };
            let path = format!("{prefix} → {}", tag.to_ascii_uppercase());
            match petal.kind {
                RadialPetalKind::Action { command, .. } => {
                    self.radial.push((Self::canonical_radial(command), path))
                }
                RadialPetalKind::SubRing { petals, .. } => self.add(&path, petals),
                _ => {}
            }
        }
    }

    fn routes(&self, op: StudioCommand) -> (Option<String>, Option<&str>) {
        use super::{NormalVerb as N, StudioCommand as Op};
        let lookup = match op {
            Op::SetPlayback(_) => Op::PlayOrStopPreview,
            Op::Transport(TransportCommand::SetTakeArmed(_)) => {
                Op::Transport(TransportCommand::ToggleTakeArmed)
            }
            Op::EnterJam | Op::LeaveJam => Op::ToggleJam,
            other => other,
        };
        let direct = match lookup {
            Op::ReviewStage
                if matches!(self.context, ChordContext::Workspace | ChordContext::Jam) =>
            {
                Some(super::performance::LiveVerb::Stage.label())
            }
            Op::MidiLearn => self.key(N::Target(crate::commands::TargetVerb::MidiLearn)),
            target if target == self.save_as => self.chord(Op::OpenSaveAs),
            _ => self.key(N::Studio(lookup)).or_else(|| self.chord(lookup)),
        };
        let path = self.path(RadialCommand::Studio(lookup));
        (direct, path)
    }

    pub(crate) fn label(&self, op: StudioCommand) -> String {
        match self.routes(op) {
            (Some(key), Some(path)) => format!("{key} · {path}"),
            (Some(key), None) => key,
            (None, Some(path)) => path.to_owned(),
            (None, None) => String::new(),
        }
    }
}

/// Both the contextual strip and Help use the keys actually consumed by Phrase Bloom.
impl ShortcutIndex {
    pub(crate) fn bloom_hints(&self) -> Vec<(String, &'static str)> {
        use BloomAction::*;
        let labels = |mode: BloomMode, select: fn(BloomAction) -> bool| {
            mode.bindings()
                .filter(|(_, action)| select(*action))
                .map(|(ch, _)| {
                    if ch.is_ascii_uppercase() {
                        key_label(KeyCode::Char(ch), KeyModifiers::SHIFT)
                    } else {
                        key_label(KeyCode::Char(ch), KeyModifiers::NONE)
                    }
                })
                .collect::<Vec<_>>()
                .join("/")
        };
        let key = |action| {
            self.bloom
                .unwrap_or(BloomMode::Compose)
                .bindings()
                .find_map(|(c, a)| {
                    (a == action).then(|| key_label(KeyCode::Char(c), KeyModifiers::NONE))
                })
                .unwrap_or_default()
        };
        if self.bloom == Some(BloomMode::Tuplet) {
            return vec![
                (
                    labels(BloomMode::Tuplet, |v| matches!(v, Split(_))),
                    "split",
                ),
                (key(CancelTuplet), "cancel split"),
            ];
        }
        let petal_labels = |sign: Option<i16>| {
            let mut specs = crate::phrase_bloom::COMPOSE_PETAL_SPECS
                .iter()
                .filter(|p| p.degree_delta.map(i16::signum) == sign)
                .collect::<Vec<_>>();
            specs.sort_by_key(|p| p.degree_delta.map(i16::unsigned_abs));
            specs
                .into_iter()
                .map(|p| p.key.to_ascii_uppercase().to_string())
                .collect::<Vec<_>>()
                .join("/")
        };
        vec![
            (petal_labels(Some(1)), "step/skip/5th/oct ↑"),
            (petal_labels(Some(-1)), "step/skip/5th/oct ↓"),
            (petal_labels(Some(0)), "repeat"),
            (petal_labels(None), "rest"),
            (
                labels(BloomMode::Compose, |v| matches!(v, Duration(_))),
                "duration",
            ),
            (key(Dotted), "dot"),
            (
                format!(
                    "{} → {}",
                    key(BeginTuplet),
                    labels(BloomMode::Tuplet, |v| matches!(v, Split(_)))
                ),
                "tuplet",
            ),
            (key(Tie), "tie"),
            (key(Voicing), "voicing"),
            (
                labels(BloomMode::Compose, |v| matches!(v, Triad(_))),
                "triad",
            ),
            (key(Close), "close halo"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::{parse_key_stroke, DeckKind};
    use cadence_core::material::Project;

    #[test]
    fn platform_chords_round_trip_in_their_own_context() {
        for &context in ChordContext::ALL {
            for binding in CHORD_BINDINGS {
                for label in chords(context, binding.verb) {
                    let key = parse_key_stroke(&label).unwrap();
                    assert_eq!(
                        resolve_chord_binding(context, key).unwrap().verb,
                        binding.verb
                    );
                }
            }
            for stroke in ["Ctrl+q", "Cmd+Shift+q"] {
                let key = parse_key_stroke(stroke).unwrap();
                assert_eq!(
                    resolve_chord_binding(context, key).unwrap().verb,
                    StudioCommand::Quit
                );
            }
        }
        for b in CHORD_BINDINGS {
            let key = KeyEvent::new(b.key, KeyModifiers::NONE);
            assert!(key.with_command_modifier().is_some());
        }
        for stroke in ["m", "h"] {
            assert!(parse_key_stroke(stroke)
                .unwrap()
                .with_command_modifier()
                .is_none());
        }
        assert!(chords(ChordContext::Settings, StudioCommand::SaveActive)
            .next()
            .is_none());
        assert!(chords(ChordContext::Settings, StudioCommand::SaveConfig)
            .next()
            .is_some());
    }

    #[test]
    fn phrase_keys_preempt_studio_and_radial_routes_until_released() {
        use NormalVerb as N;
        let mut app = App::new_in_memory(Project::demo(), "bloom.json".into()).unwrap();
        let node = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, crate::NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.view(crate::ViewOp::SelectNode { node }).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        let links = RadialCommand::OpenLinksMenu;
        let route = app.commands().shortcut_hint(links.clone()).unwrap();
        app.press_keys(["c"]).unwrap();
        assert!(app.bindings().composing());
        let keys = app.commands().palette_shortcuts();
        for verb in [
            N::OpenLeader(crate::RadialLeader::Go),
            N::OpenLeader(crate::RadialLeader::Transport),
            N::OpenLeader(crate::RadialLeader::Window),
            N::Studio(StudioCommand::GoDeck(DeckKind::Arrange)),
            N::Studio(StudioCommand::GoDeck(DeckKind::Pattern)),
            N::Studio(StudioCommand::GoDeck(DeckKind::Rack)),
            N::Studio(StudioCommand::GoDeck(DeckKind::Mixer)),
            N::Target(crate::commands::TargetVerb::ExactValueEntry),
            N::FitFrameZoom,
        ] {
            assert!(keys.hint(verb).is_none(), "{verb:?}");
        }
        assert!(keys.hint(links.clone()).is_none());
        assert!(keys
            .label(StudioCommand::GoDeck(DeckKind::Graph))
            .is_empty());
        assert!(keys.hint(StudioCommand::Undo).is_some());
        for (c, verb) in [
            ('q', N::OpenTargetPie),
            ('v', N::OpenLeader(crate::RadialLeader::Lens)),
        ] {
            assert!(app.bindings().workspace_pie_for_key(c).is_some());
            assert!(keys.hint(verb).is_some());
        }
        for c in ['g', 't', 'z'] {
            assert!(app.bindings().workspace_pie_for_key(c).is_none());
        }
        assert_eq!(
            keys.hint(N::Studio(StudioCommand::GoDeck(DeckKind::Sample)))
                .as_deref(),
            Some("5")
        );
        assert_eq!(
            keys.hint(N::Target(crate::commands::TargetVerb::DeriveTransform))
                .as_deref(),
            Some("Shift+D")
        );
        app.press_keys(["/"]).unwrap();
        assert_eq!(
            app.commands()
                .shortcut_hint(N::Studio(StudioCommand::GoDeck(DeckKind::Sample))),
            None
        );
        assert!(app
            .commands()
            .binding_hints()
            .bloom_hints()
            .iter()
            .any(|(_, desc)| *desc == "cancel split"));
        app.press_keys(["/", "c"]).unwrap();
        assert_eq!(
            app.commands().shortcut_hint(links).as_deref(),
            Some(route.as_str())
        );
    }

    #[test]
    fn overlay_and_text_capture_limit_visible_commands() {
        let mut app = App::new_in_memory(Project::demo(), "modal.json".into()).unwrap();
        assert_eq!(app.commands().shortcut_hint(HelpVerb::StartSearch), None);
        app.press_keys(["?"]).unwrap();
        assert_eq!(
            app.commands()
                .shortcut_hint(HelpVerb::StartSearch)
                .as_deref(),
            Some("/")
        );
        assert_eq!(
            app.commands()
                .shortcut_hint(NormalVerb::OpenLeader(crate::RadialLeader::Go)),
            None
        );
        assert_eq!(
            app.commands().shortcut_hint(RadialCommand::OpenLinksMenu),
            None
        );
        app.press_keys(["/"]).unwrap();
        assert_eq!(app.commands().shortcut_hint(HelpVerb::StartSearch), None);
        assert_eq!(app.commands().shortcut_hint(NormalVerb::OpenSearch), None);
    }

    #[test]
    fn learn_reserves_unbind_keys_but_preserves_delete_and_cancel() {
        let mut app = App::new_in_memory(Project::demo(), "learn.json".into()).unwrap();
        app.press_keys(["4", "m"]).unwrap();
        assert!(app.midi().learn_target().is_some());
        let keys = app.commands().binding_hints();
        assert_eq!(
            keys.hint(NormalVerb::Target(
                crate::commands::TargetVerb::DeleteContainer
            )),
            None
        );
        assert_eq!(keys.hint(NormalVerb::GoBack), None);
        assert_eq!(
            keys.hint(NormalVerb::Target(
                crate::commands::TargetVerb::DeleteOrClear
            ))
            .as_deref(),
            Some("Delete")
        );
        app.press_keys(["m"]).unwrap();
        assert_eq!(
            app.commands()
                .shortcut_hint(NormalVerb::Target(
                    crate::commands::TargetVerb::DeleteOrClear
                ))
                .as_deref(),
            Some("X")
        );
    }

    #[test]
    fn studio_and_jam_offer_distinct_shortcuts() {
        let mut app = App::new_in_memory(Project::demo(), "keyboard.json".into()).unwrap();
        let studio = app.commands().palette_shortcuts();
        let help = studio.help_entries();
        let decks = help.iter().find(|entry| entry.category == "DECKS").unwrap();
        for (key, deck) in [
            ("1", DeckKind::Arrange),
            ("2", DeckKind::Pattern),
            ("3", DeckKind::Rack),
            ("4", DeckKind::Mixer),
            ("5", DeckKind::Sample),
        ] {
            let label = studio.label(StudioCommand::GoDeck(deck));
            assert_eq!(label.split(" · ").next(), Some(key));
            assert!(decks.keys.contains(&format!("{key} {}", deck.lens_name())));
        }
        let graph = StudioCommand::GoDeck(DeckKind::Graph);
        assert_eq!(studio.label(graph), "G → E → 2");
        app.press_keys(["Cmd+j"]).unwrap();
        let jam = app.commands().palette_shortcuts();
        assert!(jam.label(graph).is_empty());
        assert!(jam
            .label(StudioCommand::GoDeck(DeckKind::Arrange))
            .is_empty());
        assert!(jam.chord(StudioCommand::ToggleJam).is_some());
        assert!(jam.chord(StudioCommand::SaveActive).is_none());
    }
}
