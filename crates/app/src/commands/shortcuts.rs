//! Shortcut labels are projections of effective bindings and tagged radial paths.
//! The palette describes its calling context. Help documents Studio and names
//! the separate contexts that intercept keys, such as Settings and Phrase Bloom.
use super::bindings::{CHORD_BINDINGS, NORMAL_BINDINGS};
use super::{
    resolve_chord_binding, resolve_normal_binding, resolve_scoped_binding, BindingScope,
    ChordContext, ChordMod, ChordVerb, NormalScope, NormalVerb, ScopedBinding, StaticPaletteOp,
};
use crate::{
    format_key_stroke, App, DeckKind, FileHubTab, KeyCode, KeyEvent, KeyModifiers, RadialCommand,
    RadialLeader, RadialPetal, RadialPetalKind,
};

pub(crate) struct ShortcutIndex {
    studio: Option<NormalScope>,
    context: ChordContext,
    radial: Vec<(RadialCommand, String)>,
}

impl App {
    pub(crate) fn palette_shortcuts(&self) -> ShortcutIndex {
        let context = self.chord_context();
        if context != ChordContext::Workspace {
            return ShortcutIndex {
                studio: None,
                context,
                radial: Vec::new(),
            };
        }
        let mut index = self.studio_shortcuts();
        index.leader(
            NormalVerb::OpenLensPie,
            self.build_leader_radial_ring(RadialLeader::Lens).petals,
        );
        index.leader(
            NormalVerb::OpenTargetPie,
            self.build_radial_ring(self.radial_target_from_focus())
                .petals,
        );
        index
    }

    pub(crate) fn studio_shortcuts(&self) -> ShortcutIndex {
        let mut index = ShortcutIndex {
            studio: Some(self.normal_scope()),
            context: ChordContext::Workspace,
            radial: Vec::new(),
        };
        for (leader, verb) in [
            (RadialLeader::Go, NormalVerb::OpenGoPie),
            (RadialLeader::Transport, NormalVerb::OpenTransportPie),
            (RadialLeader::Window, NormalVerb::OpenLayoutPie),
        ] {
            index.leader(verb, self.build_leader_radial_ring(leader).petals);
        }
        index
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

pub(super) fn modal_key<S: BindingScope, V: Copy + Eq>(
    table: &'static [ScopedBinding<S, V>],
    scope: S::Context,
    verb: V,
) -> String {
    table
        .iter()
        .find(|b| {
            b.verb == verb
                && resolve_scoped_binding(table, scope, b.key).is_some_and(|v| v.verb == verb)
        })
        .map(|b| key_label(b.key, KeyModifiers::NONE))
        .unwrap_or_default()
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
                let binding = resolve_normal_binding(self.studio?, KeyEvent::new(b.key, mods))?;
                (binding.verb == verb).then(|| key_label(b.key, mods))
            })
    }

    pub(crate) fn key(&self, verb: NormalVerb) -> Option<String> {
        self.keys(verb).next()
    }

    pub(crate) fn chord(&self, verb: ChordVerb) -> Option<String> {
        chords(self.context, verb).next()
    }

    fn leader(&mut self, verb: NormalVerb, petals: Vec<RadialPetal>) {
        if let Some(key) = self.key(verb) {
            self.add(&key, petals);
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

    pub(crate) fn label(&self, op: StaticPaletteOp) -> String {
        use super::{ChordVerb as C, NormalVerb as N, StaticPaletteOp as Op};
        let direct = match op {
            Op::GoDeck(DeckKind::Arrange) => self.key(N::FocusArrange),
            Op::GoDeck(DeckKind::Pattern) => self.key(N::FocusPattern),
            Op::GoDeck(DeckKind::Rack) => self.key(N::FocusRack),
            Op::GoDeck(DeckKind::Mixer) => self.key(N::FocusMixer),
            Op::GoDeck(DeckKind::Sample) => self.key(N::FocusSample),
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
            Op::ToggleZoom => Some(RadialCommand::WindowZoomActive),
            Op::ToggleOutputMonitor => Some(RadialCommand::GoDeck(DeckKind::Output)),
            Op::ZoomViewIn => Some(RadialCommand::WindowZoomView(1)),
            Op::ZoomViewOut => Some(RadialCommand::WindowZoomView(-1)),
            Op::ZoomViewReset => Some(RadialCommand::WindowZoomViewReset),
            Op::OpenSettings => Some(RadialCommand::OpenSettings),
            Op::OpenHelp => Some(RadialCommand::OpenHelp),
            Op::BrowseSamples => Some(RadialCommand::BrowseSamples),
            Op::OpenFileHub(FileHubTab::Quick) => Some(RadialCommand::OpenFileHub),
            _ => None,
        };
        let path = radial.and_then(|cmd| self.path(cmd));
        match (direct, path) {
            (Some(key), Some(path)) => format!("{key} · {path}"),
            (Some(key), None) => key,
            (None, Some(path)) => path.to_owned(),
            (None, None) => self
                .radial
                .iter()
                .find_map(|(command, path)| {
                    use RadialCommand as R;
                    let matches = match (op, command) {
                        (Op::SampleAutoSlice, R::SampleDetectTransients { .. })
                        | (Op::SampleGridSlice, R::SampleEqualGridSlice { .. })
                        | (Op::SampleSliceToKit, R::SampleBuildPadKit { .. })
                        | (Op::SampleWriteRiffMeta, R::SampleWriteRiff { .. })
                        | (Op::FreezeNode, R::FreezeNode { .. })
                        | (Op::DiscardTake, R::DiscardTake)
                        | (Op::RescanAudio, R::DevicesRescan)
                        | (Op::RestartAudio, R::DevicesRestartAudio)
                        | (Op::AudioPanic, R::DevicesAudioPanic) => true,
                        (Op::SampleProcess(action), R::SampleProcess { op, .. }) => action == *op,
                        (Op::GoDevices(tab), R::SetDevicesTab(active)) => tab == *active,
                        _ => false,
                    };
                    matches.then(|| path.clone())
                })
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_key_stroke;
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
