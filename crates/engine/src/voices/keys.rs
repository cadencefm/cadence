//! The keys held down by hand on one rack.

use crate::modular_voice::Struck;
use cadence_id::RackId;
use cadence_notation::note::MidiNote;

/// The keys held down on one rack, in the order they went down, each with how hard.
/// A zone played one note at a time falls back to the last of them that plays it
/// when the key it is sounding comes up.
#[derive(Clone, Copy, Debug)]
pub(super) struct KeysDown {
    rack: Option<RackId>,
    keys: [(MidiNote, Struck); 128],
    len: usize,
}

impl KeysDown {
    pub(super) const NONE: Self = Self {
        rack: None,
        keys: [(MidiNote::nearest(0), Struck::NOT_AT_ALL); 128],
        len: 0,
    };

    /// No keys, on `rack`.
    pub(super) const fn on(rack: RackId) -> Self {
        Self {
            rack: Some(rack),
            ..Self::NONE
        }
    }

    /// The rack the keys are held on, when there is one.
    pub(super) const fn rack(&self) -> Option<RackId> {
        self.rack
    }

    /// Whether no keys are currently held down.
    pub(super) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Lets a key up.
    pub(super) fn lift(&mut self, key: MidiNote) {
        let mut down = self.keys.iter().take(self.len);
        if let Some(index) = down.position(|&(held, _)| held == key) {
            // Each key down after it moves one place towards the first.
            if let Some(after) = self.keys.get_mut(index..self.len) {
                after.rotate_left(after.len().min(1));
            }
            self.len -= 1;
        }
    }

    /// Puts a key down, as the last one down.
    pub(super) fn press(&mut self, key: MidiNote, struck: Struck) {
        self.lift(key);
        if let Some(free) = self.keys.get_mut(self.len) {
            *free = (key, struck);
            self.len += 1;
        }
    }

    /// The key that went down last among those `wanted` takes.
    pub(super) fn last(
        &self,
        wanted: impl Fn(MidiNote, Struck) -> bool,
    ) -> Option<(MidiNote, Struck)> {
        let down = self.keys.iter().take(self.len).rev();
        down.copied().find(|&(key, struck)| wanted(key, struck))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_key_down_that_is_wanted_is_the_one_fallen_back_to() {
        let key = MidiNote::nearest;
        let hard = Struck::new;
        let mut down = KeysDown::on(RackId::FIRST);
        assert_eq!(down.rack(), Some(RackId::FIRST));
        assert_eq!(down.last(|_, _| true), None);
        down.press(key(60), hard(0.5));
        down.press(key(64), hard(0.7));
        down.press(key(67), hard(0.9));
        assert_eq!(down.last(|_, _| true), Some((key(67), hard(0.9))));
        assert_eq!(
            down.last(|held, _| held != key(67)),
            Some((key(64), hard(0.7)))
        );
        assert_eq!(
            down.last(|_, struck| struck.get() < 0.6),
            Some((key(60), hard(0.5)))
        );

        // A key pressed again is the last one down, at how hard it was last pressed.
        down.press(key(60), hard(0.3));
        assert_eq!(down.last(|_, _| true), Some((key(60), hard(0.3))));
        down.lift(key(60));
        down.lift(key(61));
        assert_eq!(down.last(|_, _| true), Some((key(67), hard(0.9))));
        down.lift(key(67));
        down.lift(key(64));
        assert_eq!(down.last(|_, _| true), None);
    }

    #[test]
    fn no_more_keys_are_held_than_there_are() {
        let mut down = KeysDown::NONE;
        assert_eq!(down.rack(), None);
        for round in 0..2 {
            for key in 0..=127_i32 {
                down.press(MidiNote::nearest(key), Struck::new(f32::from(round as u8)));
            }
        }
        let all = Struck::new(1.0);
        assert_eq!(down.last(|_, _| true), Some((MidiNote::nearest(127), all)));
        assert_eq!(
            down.last(|key, _| key.get() == 0),
            Some((MidiNote::nearest(0), all))
        );
    }
}
