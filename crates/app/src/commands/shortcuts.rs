//! Shortcut labels are projections of effective bindings and tagged radial paths.
//! The palette describes its calling context. Help documents Studio and names
//! the separate contexts that intercept keys, such as Settings and Phrase Bloom.
use super::bindings::{self, CHORD_BINDINGS, NORMAL_BINDINGS};
use super::{
    resolve_chord_binding, resolve_normal_binding, resolve_scoped_binding, BindingScope,
    BloomAction, BloomMode, ChordContext, ChordMod, ChordVerb, ConfirmVerb, FileHubExportVerb,
    FileHubSaveVerb, HelpVerb, InspectVerb, NormalScope, NormalVerb, OverlaySubMode, PropertyVerb,
    ScopedBinding, SettingsVerb, StaticPaletteOp, TransportCommand,
};
use crate::{
    format_key_stroke, App, FileHubTab, KeyCode, KeyEvent, KeyModifiers, RadialCommand,
    RadialLeader, RadialPetal, RadialPetalKind,
};

use crate::state::{ActiveOverlay, OverlayCard};

/// A snapshot contains only the shortcut context and already-resolved radial paths.
/// Looking up a hint on it never calls into command construction or the renderer.
pub(crate) struct ShortcutIndex {
    studio: Option<NormalScope>,
    context: ChordContext,
    bloom: Option<BloomMode>,
    modal: Option<Sheet>,
    pub(super) browser: Option<super::browser::BrowserScope>,
    learning: bool,
    radial: Vec<(RadialCommand, String)>,
}

#[derive(Clone, Copy)]
enum Sheet {
    Confirm,
    Help,
    Inspector(OverlayCard),
    Settings,
    SongProperties(OverlaySubMode),
    Save,
    Export(OverlaySubMode),
}

impl App {
    pub(crate) fn binding_hints(&self) -> ShortcutIndex {
        let context = self.chord_context();
        let modal = if self.top_overlay_captures_text() {
            None
        } else {
            match self.overlays().top() {
                Some(ActiveOverlay::Confirm(_)) => Some(Sheet::Confirm),
                Some(ActiveOverlay::Card {
                    kind: OverlayCard::Help,
                    ..
                }) => Some(Sheet::Help),
                Some(ActiveOverlay::Card { kind, .. }) => Some(Sheet::Inspector(*kind)),
                Some(ActiveOverlay::Settings) => Some(Sheet::Settings),
                Some(ActiveOverlay::SongProperties(song)) => {
                    Some(Sheet::SongProperties(if song.editing_values {
                        OverlaySubMode::Edit
                    } else {
                        OverlaySubMode::Browse
                    }))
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
            studio: (context == ChordContext::Workspace).then(|| self.normal_scope()),
            context,
            bloom: self.bloom_input(),
            modal,
            browser: super::browser::BrowserScope::active(self),
            learning: self.midi().learn_target().is_some(),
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
            index.add_leaders(self);
            index.add_ring(NormalVerb::OpenLeader(crate::RadialLeader::Lens), || {
                self.build_leader_radial_ring(RadialLeader::Lens)
            });
            index.add_ring(NormalVerb::OpenTargetPie, || {
                self.build_radial_ring(self.radial_target_from_focus())
            });
        }
        index
    }

    /// Help is the reference for Studio even when opened from a different responder.
    pub(crate) fn studio_shortcuts(&self) -> ShortcutIndex {
        let mut index = ShortcutIndex {
            studio: Some(self.normal_scope()),
            context: ChordContext::Workspace,
            bloom: None,
            modal: None,
            browser: None,
            learning: false,
            radial: Vec::new(),
        };
        index.add_leaders(self);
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

impl ShortcutHint for NormalVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        index.key(self)
    }
}

impl ShortcutHint for ChordVerb {
    fn lookup(self, index: &ShortcutIndex) -> Option<String> {
        index.chord(self)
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
        index.hint(RadialCommand::Transport(self))
    }
}

impl ShortcutHint for StaticPaletteOp {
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
        let Sheet::Confirm = index.modal? else {
            return None;
        };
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

pub(super) fn chords(context: ChordContext, verb: ChordVerb) -> impl Iterator<Item = String> {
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
                NormalVerb::TogglePlay => Jam::Play,
                NormalVerb::ToggleSongLoop => Jam::ToggleLoop,
                NormalVerb::OpenHelp => Jam::Help,
                NormalVerb::OpenPalette => Jam::Palette,
                _ => return None,
            };
            return Some(command.label());
        }
        self.keys(verb).next()
    }

    pub(crate) fn chord(&self, verb: ChordVerb) -> Option<String> {
        chords(self.context, verb).next()
    }

    pub(crate) fn hint(&self, verb: impl ShortcutHint) -> Option<String> {
        verb.lookup(self)
    }

    fn add_leaders(&mut self, app: &App) {
        for leader in [
            RadialLeader::Go,
            RadialLeader::Transport,
            RadialLeader::Window,
        ] {
            self.add_ring(NormalVerb::OpenLeader(leader), || {
                app.build_leader_radial_ring(leader)
            });
        }
    }

    fn add_ring(&mut self, verb: NormalVerb, build: impl FnOnce() -> crate::RadialRing) {
        if let Some(key) = self.key(verb) {
            self.add(&key, build().petals);
        }
    }

    pub(super) fn path(&self, command: RadialCommand) -> Option<&str> {
        self.radial
            .iter()
            .find(|(c, _)| *c == command)
            .map(|(_, path)| path.as_str())
    }

    fn add(&mut self, prefix: &str, petals: Vec<RadialPetal>) {
        for petal in petals {
            let Some(tag) = petal.tag else { continue };
            let path = format!("{prefix} → {}", tag.to_ascii_uppercase());
            match petal.kind {
                RadialPetalKind::Action { command, .. } => self.radial.push((command, path)),
                RadialPetalKind::SubRing { petals, .. } => self.add(&path, petals),
                _ => {}
            }
        }
    }

    fn routes(&self, op: StaticPaletteOp) -> (Option<String>, Option<&str>) {
        use super::{ChordVerb as C, NormalVerb as N, StaticPaletteOp as Op};
        let direct = match op {
            Op::GoDeck(kind) => self.key(N::FocusDeck(kind)),
            Op::ToggleLoop => self.key(N::ToggleSongLoop),
            Op::OpenHelp => self.key(N::OpenHelp),
            Op::MidiLearn => self.key(N::MidiLearn),
            Op::OpenFileHub(FileHubTab::Quick) => self.chord(C::OpenFileHubQuick),
            Op::OpenFileHub(FileHubTab::Save) => self.chord(C::OpenSaveAs),
            Op::OpenFileHub(FileHubTab::Export) => self.chord(C::OpenExport),
            Op::BrowseSamples => self.chord(C::BrowseSamples),
            Op::OpenSettings => self.chord(C::OpenSettings),
            Op::NewProject => self.chord(C::NewProject),
            Op::Quit => self.chord(C::Quit),
            Op::Undo => self.chord(C::Undo),
            Op::Redo => self.chord(C::Redo),
            Op::CreateNode => self.chord(C::BeginCreate),
            Op::ZoomViewIn => self.chord(C::ZoomIn),
            Op::ZoomViewOut => self.chord(C::ZoomOut),
            Op::ZoomViewReset => self.chord(C::ZoomReset),
            _ => None,
        };
        let radial = match op {
            Op::GoDeck(kind) => Some(RadialCommand::GoDeck(kind)),
            Op::Transport(cmd) => Some(RadialCommand::Transport(cmd)),
            Op::LayoutPreset(n) => Some(RadialCommand::WindowLayoutPreset(n)),
            Op::ToggleOutputMonitor => Some(RadialCommand::ToggleOutputMonitor),
            Op::ToggleZoom => Some(RadialCommand::WindowZoomActive),
            Op::ZoomViewIn => Some(RadialCommand::WindowZoomView(1)),
            Op::ZoomViewOut => Some(RadialCommand::WindowZoomView(-1)),
            Op::ZoomViewReset => Some(RadialCommand::WindowZoomViewReset),
            Op::OpenSettings => Some(RadialCommand::OpenSettings),
            Op::OpenHelp => Some(RadialCommand::OpenHelp),
            Op::BrowseSamples => Some(RadialCommand::BrowseSamples),
            Op::OpenFileHub(FileHubTab::Quick) => Some(RadialCommand::OpenFileHub),
            _ => None,
        };
        let path = radial.and_then(|cmd| self.path(cmd)).or_else(|| {
            self.radial.iter().find_map(|(command, path)| {
                use RadialCommand as R;
                let matches = match (op, command) {
                    (Op::SampleAutoSlice, R::SampleDetectTransients { .. })
                    | (Op::SampleGridSlice, R::SampleEqualGridSlice { .. })
                    | (Op::SampleSliceToKit, R::SampleBuildPadKit { .. })
                    | (Op::SampleWriteRiffMeta, R::SampleWriteRiff { .. })
                    | (
                        Op::FreezeNode,
                        R::Stage {
                            command: crate::StageCommand::Freeze,
                            ..
                        },
                    )
                    | (Op::DiscardTake, R::DiscardTake)
                    | (Op::RescanAudio, R::DevicesRescan)
                    | (Op::RestartAudio, R::DevicesRestartAudio)
                    | (Op::AudioPanic, R::DevicesAudioPanic) => true,
                    (Op::SampleProcess(action), R::SampleProcess { op, .. }) => action == *op,
                    (Op::GoDevices(tab), R::SetDevicesTab(active)) => tab == *active,
                    _ => false,
                };
                matches.then_some(path.as_str())
            })
        });
        (direct, path)
    }

    pub(crate) fn label(&self, op: StaticPaletteOp) -> String {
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
                    ChordVerb::Quit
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
        assert!(chords(ChordContext::Settings, ChordVerb::SaveActive)
            .next()
            .is_none());
        assert!(chords(ChordContext::Settings, ChordVerb::SaveConfig)
            .next()
            .is_some());
    }

    #[test]
    fn phrase_keys_preempt_studio_and_radial_routes_until_released() {
        use NormalVerb as N;
        let mut app = App::new_in_memory(Project::demo(), "bloom.json".into()).unwrap();
        let node = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, crate::NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.apply(crate::Action::SelectNode { node }).unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        let links = RadialCommand::OpenLinksMenu;
        let route = app.shortcut_hint(links.clone()).unwrap();
        app.press_keys(["c"]).unwrap();
        assert!(app.is_compose_halo_active());
        let keys = app.palette_shortcuts();
        for verb in [
            N::OpenLeader(crate::RadialLeader::Go),
            N::OpenLeader(crate::RadialLeader::Transport),
            N::OpenLeader(crate::RadialLeader::Window),
            N::FocusDeck(DeckKind::Arrange),
            N::FocusDeck(DeckKind::Pattern),
            N::FocusDeck(DeckKind::Rack),
            N::FocusDeck(DeckKind::Mixer),
            N::ExactValueEntry,
            N::FitFrameZoom,
        ] {
            assert!(keys.hint(verb).is_none(), "{verb:?}");
        }
        assert!(keys.hint(links.clone()).is_none());
        assert!(keys
            .label(StaticPaletteOp::GoDeck(DeckKind::Graph))
            .is_empty());
        assert!(keys.hint(ChordVerb::Undo).is_some());
        for (c, verb) in [
            ('q', N::OpenTargetPie),
            ('v', N::OpenLeader(crate::RadialLeader::Lens)),
        ] {
            assert!(app.workspace_pie_for_key(c).is_some());
            assert!(keys.hint(verb).is_some());
        }
        for c in ['g', 't', 'z'] {
            assert!(app.workspace_pie_for_key(c).is_none());
        }
        assert_eq!(
            keys.hint(N::FocusDeck(DeckKind::Sample)).as_deref(),
            Some("5")
        );
        assert_eq!(keys.hint(N::DeriveTransform).as_deref(), Some("Shift+D"));
        app.press_keys(["/"]).unwrap();
        assert_eq!(app.shortcut_hint(N::FocusDeck(DeckKind::Sample)), None);
        assert!(app
            .binding_hints()
            .bloom_hints()
            .iter()
            .any(|(_, desc)| *desc == "cancel split"));
        app.press_keys(["/", "c"]).unwrap();
        assert_eq!(app.shortcut_hint(links).as_deref(), Some(route.as_str()));
    }

    #[test]
    fn overlay_and_text_capture_limit_visible_commands() {
        let mut app = App::new_in_memory(Project::demo(), "modal.json".into()).unwrap();
        assert_eq!(app.shortcut_hint(HelpVerb::StartSearch), None);
        app.press_keys(["?"]).unwrap();
        assert_eq!(
            app.shortcut_hint(HelpVerb::StartSearch).as_deref(),
            Some("/")
        );
        assert_eq!(
            app.shortcut_hint(NormalVerb::OpenLeader(crate::RadialLeader::Go)),
            None
        );
        assert_eq!(app.shortcut_hint(RadialCommand::OpenLinksMenu), None);
        app.press_keys(["/"]).unwrap();
        assert_eq!(app.shortcut_hint(HelpVerb::StartSearch), None);
        assert_eq!(app.shortcut_hint(NormalVerb::OpenSearch), None);
    }

    #[test]
    fn learn_reserves_unbind_keys_but_preserves_delete_and_cancel() {
        let mut app = App::new_in_memory(Project::demo(), "learn.json".into()).unwrap();
        app.press_keys(["4", "m"]).unwrap();
        assert!(app.midi().learn_target().is_some());
        let keys = app.binding_hints();
        assert_eq!(keys.hint(NormalVerb::DeleteContainer), None);
        assert_eq!(keys.hint(NormalVerb::GoBack), None);
        assert_eq!(
            keys.hint(NormalVerb::DeleteOrClear).as_deref(),
            Some("Delete")
        );
        app.press_keys(["m"]).unwrap();
        assert_eq!(
            app.shortcut_hint(NormalVerb::DeleteOrClear).as_deref(),
            Some("X")
        );
    }

    #[test]
    fn studio_and_jam_offer_distinct_shortcuts() {
        let mut app = App::new_in_memory(Project::demo(), "keyboard.json".into()).unwrap();
        let studio = app.palette_shortcuts();
        let help = studio.help_entries();
        let decks = help.iter().find(|entry| entry.category == "DECKS").unwrap();
        for (key, deck) in [
            ("1", DeckKind::Arrange),
            ("2", DeckKind::Pattern),
            ("3", DeckKind::Rack),
            ("4", DeckKind::Mixer),
            ("5", DeckKind::Sample),
        ] {
            let label = studio.label(StaticPaletteOp::GoDeck(deck));
            assert_eq!(label.split(" · ").next(), Some(key));
            assert!(decks.keys.contains(&format!("{key} {}", deck.lens_name())));
        }
        let graph = StaticPaletteOp::GoDeck(DeckKind::Graph);
        assert_eq!(studio.label(graph), "G → E → 2");
        app.press_keys(["Cmd+j"]).unwrap();
        let jam = app.palette_shortcuts();
        assert!(jam.label(graph).is_empty());
        assert!(jam
            .label(StaticPaletteOp::GoDeck(DeckKind::Arrange))
            .is_empty());
        assert!(jam.chord(ChordVerb::ToggleJam).is_some());
        assert!(jam.chord(ChordVerb::SaveActive).is_none());
    }
}
