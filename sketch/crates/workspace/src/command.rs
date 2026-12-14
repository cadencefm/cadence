//! The command catalog: one identity per thing the user can ask for. Keys,
//! the palette, radials, Help, MIDI bindings and the control protocol all
//! read this table. A command is a value because it is listed, bound and
//! sent. It travels the chain like any other event: the responder that
//! understands it consumes it, and the workspace handles the global ones.

use cadence_view::input::KeyPress;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    PlayOrStop,
    Launch,
    Mute,
    BrowsePresets,
    Undo,
    Redo,
    Save,
    Quit,
}

pub struct Spec {
    /// Stable name: the control protocol and saved bindings use it.
    pub name: &'static str,
    /// The one label shown everywhere the command appears.
    pub label: &'static str,
}

impl Command {
    pub const ALL: [Self; 8] = [
        Self::PlayOrStop,
        Self::Launch,
        Self::Mute,
        Self::BrowsePresets,
        Self::Undo,
        Self::Redo,
        Self::Save,
        Self::Quit,
    ];

    pub fn spec(self) -> Spec {
        let (name, label) = match self {
            Self::PlayOrStop => ("play_or_stop", "Play / Stop"),
            Self::Launch => ("launch", "Launch"),
            Self::Mute => ("mute", "Mute"),
            Self::BrowsePresets => ("browse_presets", "Browse Presets"),
            Self::Undo => ("undo", "Undo"),
            Self::Redo => ("redo", "Redo"),
            Self::Save => ("save", "Save"),
            Self::Quit => ("quit", "Quit"),
        };
        Spec { name, label }
    }
}

pub fn bound(key: &KeyPress) -> Option<Command> {
    match (key.key, key.modifiers.command, key.modifiers.shift) {
        (' ', false, _) => Some(Command::PlayOrStop),
        ('a', false, _) => Some(Command::Launch),
        ('w', false, _) => Some(Command::Mute),
        ('p', false, _) => Some(Command::BrowsePresets),
        ('z', true, false) => Some(Command::Undo),
        ('z', true, true) => Some(Command::Redo),
        ('s', true, _) => Some(Command::Save),
        ('q', true, _) => Some(Command::Quit),
        _ => None,
    }
}
