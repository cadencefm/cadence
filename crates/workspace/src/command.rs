//! The command catalog: one identity for each thing the user can ask for.
//!
//! Keys, the palette, radials, Help, controller bindings and the control protocol all
//! read this table. A command is a value because it is listed, bound and sent. It is
//! named for what the user asks, not for the lens that answers, and it travels the
//! chain like any other event: the responder that understands it consumes it.

use cadence_view::input::KeyPress;

/// What a command is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// Its name in the control protocol and in saved bindings.
    pub name: &'static str,
    /// The one label shown wherever the command appears.
    pub label: &'static str,
}

macro_rules! catalog {
    ($($(#[$doc:meta])* $command:ident => ($name:literal, $label:literal),)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command {
            $($(#[$doc])* $command,)+
        }

        impl Command {
            /// Every command, in the order the catalog lists them.
            pub const ALL: &'static [Self] = &[$(Self::$command,)+];

            pub const fn spec(self) -> Spec {
                match self {
                    $(Self::$command => Spec { name: $name, label: $label },)+
                }
            }
        }
    };
}

catalog! {
    PlayOrStop => ("play_or_stop", "Play / Stop"),
    /// Has the selected item's lane play it now, in the place of what is written.
    Launch => ("launch", "Launch"),
    Mute => ("mute", "Mute"),
    BrowsePresets => ("browse_presets", "Browse Presets"),
    Undo => ("undo", "Undo"),
    Redo => ("redo", "Redo"),
    Save => ("save", "Save"),
    Quit => ("quit", "Quit"),
}

impl Command {
    /// The command with this name in the control protocol.
    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter().copied();
        all.find(|command| command.spec().name == name)
    }
}

/// The command a key is bound to.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_command_has_a_name_of_its_own_and_is_found_by_it() {
        let names: HashSet<_> = Command::ALL
            .iter()
            .map(|command| command.spec().name)
            .collect();
        assert_eq!(names.len(), Command::ALL.len());
        for &command in Command::ALL {
            assert_eq!(Command::named(command.spec().name), Some(command));
        }
    }
}
