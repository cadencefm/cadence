//! The command catalog: one identity for each thing the user can ask for.
//!
//! Keys, the palette, radials, Help, controller bindings and the control protocol all
//! read this table. A command is a value because it is listed, bound and sent. It is
//! named for what the user asks, not for the lens that answers, and it travels the
//! chain like any other event: the responder that understands it consumes it.

use cadence_view::input::{Key, KeyPress, Modifiers};

/// What a command is called, and the key that asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// Its name in the control protocol and in saved bindings.
    pub name: &'static str,
    /// The one label shown wherever the command appears.
    pub label: &'static str,
    /// The key it is on until the user binds another.
    pub key: Option<Chord>,
}

/// A key with the modifiers held as it is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: Key,
    pub modifiers: Modifiers,
}

const PLAIN: Modifiers = Modifiers {
    shift: false,
    alt: false,
    command: false,
};

const fn key(key: char) -> Option<Chord> {
    let (key, modifiers) = (Key::Char(key), PLAIN);
    Some(Chord { key, modifiers })
}

const fn command(key: char) -> Option<Chord> {
    let modifiers = Modifiers {
        command: true,
        ..PLAIN
    };
    let key = Key::Char(key);
    Some(Chord { key, modifiers })
}

const fn command_shift(key: char) -> Option<Chord> {
    let modifiers = Modifiers {
        command: true,
        shift: true,
        ..PLAIN
    };
    let key = Key::Char(key);
    Some(Chord { key, modifiers })
}

macro_rules! catalog {
    ($($(#[$doc:meta])* $command:ident => ($name:literal, $label:literal, $key:expr),)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command {
            $($(#[$doc])* $command,)+
        }

        impl Command {
            /// Every command, in the order the catalog lists them.
            pub const ALL: &'static [Self] = &[$(Self::$command,)+];

            pub const fn spec(self) -> Spec {
                match self {
                    $(Self::$command => Spec { name: $name, label: $label, key: $key },)+
                }
            }
        }
    };
}

catalog! {
    PlayOrStop => ("play_or_stop", "Play / Stop", key(' ')),
    /// Has the selected item's lane play it now, in the place of what is written.
    Launch => ("launch", "Launch", key('a')),
    Mute => ("mute", "Mute", key('w')),
    BrowsePresets => ("browse_presets", "Browse Presets", key('p')),
    Undo => ("undo", "Undo", command('z')),
    Redo => ("redo", "Redo", command_shift('z')),
    ZoomIn => ("zoom_in", "Zoom In", command('=')),
    ZoomOut => ("zoom_out", "Zoom Out", command('-')),
    ZoomFit => ("zoom_fit", "Fit Whole View", command('0')),
    Save => ("save", "Save", command('s')),
    Quit => ("quit", "Quit", command('q')),
}

impl Command {
    /// The command with this name in the control protocol.
    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter().copied();
        all.find(|command| command.spec().name == name)
    }

    /// The command a key press asks for.
    pub fn on(press: &KeyPress) -> Option<Self> {
        let pressed = Chord {
            key: press.key,
            modifiers: press.modifiers,
        };
        let mut all = Self::ALL.iter().copied();
        all.find(|command| command.spec().key == Some(pressed))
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

    #[test]
    fn no_two_commands_are_on_one_key_and_each_key_finds_its_command() {
        let keyed = || {
            Command::ALL
                .iter()
                .filter_map(|command| Some((*command, command.spec().key?)))
        };
        let keys: HashSet<Chord> = keyed().map(|(_, key)| key).collect();
        assert_eq!(keys.len(), keyed().count());
        for (command, Chord { key, modifiers }) in keyed() {
            let repeat = false;
            let press = KeyPress {
                key,
                modifiers,
                repeat,
            };
            assert_eq!(Command::on(&press), Some(command));
        }
        let unbound = KeyPress {
            key: Key::Char('z'),
            modifiers: PLAIN,
            repeat: false,
        };
        assert_eq!(Command::on(&unbound), None);
    }
}
