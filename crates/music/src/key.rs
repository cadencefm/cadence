//! A key: a root note and the scale built on it.

use std::fmt;

/// A root note and a scale: one to twelve pitch classes counted from the root, rising,
/// the first of them the root itself.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    root_midi: u8,
    scale: Vec<i8>,
}

/// A root that is no MIDI note, or steps that are no scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAKey;

impl fmt::Display for NotAKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a key is a MIDI root and one to twelve rising pitch classes from 0")
    }
}

impl std::error::Error for NotAKey {}

impl Key {
    pub fn new(root_midi: u8, scale: Vec<i8>) -> Result<Self, NotAKey> {
        let rises_from_root = scale.first() == Some(&0)
            && scale.len() <= 12
            && scale.iter().all(|class| (0..=11).contains(class))
            && scale.windows(2).all(|pair| pair[0] < pair[1]);
        if root_midi <= 127 && rises_from_root {
            Ok(Self { root_midi, scale })
        } else {
            Err(NotAKey)
        }
    }

    pub const fn root_midi(&self) -> u8 {
        self.root_midi
    }

    pub fn scale(&self) -> &[i8] {
        &self.scale
    }

    pub fn into_parts(self) -> (u8, Vec<i8>) {
        (self.root_midi, self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_a_midi_root_and_a_rising_scale_from_it() {
        let major = vec![0, 2, 4, 5, 7, 9, 11];
        let key = Key::new(60, major.clone()).unwrap();
        assert_eq!((key.root_midi(), key.scale()), (60, major.as_slice()));
        assert_eq!(Key::new(0, vec![0]).map(Key::into_parts), Ok((0, vec![0])));
        assert_eq!(
            Key::new(127, (0..12).collect()).map(|key| key.scale().len()),
            Ok(12)
        );
        for scale in [
            vec![],
            vec![2, 4],
            vec![0, 4, 4],
            vec![0, 7, 5],
            vec![0, 12],
            vec![0, -1],
        ] {
            assert_eq!(Key::new(60, scale), Err(NotAKey));
        }
        assert_eq!(Key::new(128, major), Err(NotAKey));
    }
}
