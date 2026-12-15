//! The keys and velocities a zone answers to, and the group it chokes with.

use std::num::NonZeroU8;

/// The highest key there is.
pub const TOP_KEY: u8 = 127;

/// A run of keys, lowest to highest: never out of order, never past the top key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyRange {
    low: u8,
    high: u8,
}

impl KeyRange {
    /// Every key.
    pub const ALL: Self = Self {
        low: 0,
        high: TOP_KEY,
    };

    /// The keys from `low` to `high`, unless they are out of order or past the top key.
    pub const fn new(low: u8, high: u8) -> Option<Self> {
        if low <= high && high <= TOP_KEY {
            Some(Self { low, high })
        } else {
            None
        }
    }

    /// One key alone, unless it is past the top key.
    pub const fn only(key: u8) -> Option<Self> {
        Self::new(key, key)
    }

    /// One key alone: `key`, or the top key when `key` is past it.
    pub const fn nearest(key: u8) -> Self {
        let key = if key > TOP_KEY { TOP_KEY } else { key };
        Self {
            low: key,
            high: key,
        }
    }

    #[inline]
    pub const fn low(self) -> u8 {
        self.low
    }

    #[inline]
    pub const fn high(self) -> u8 {
        self.high
    }

    #[inline]
    pub const fn contains(self, key: u8) -> bool {
        self.low <= key && key <= self.high
    }

    pub const fn is_one_key(self) -> bool {
        self.low == self.high
    }

    pub const fn is_all(self) -> bool {
        self.low == 0 && self.high == TOP_KEY
    }

    /// This range with its low end moved to `key`, no further than the top key. The
    /// high end goes along when the low end passes it.
    pub fn with_low(self, key: u8) -> Self {
        let low = key.min(TOP_KEY);
        Self {
            low,
            high: self.high.max(low),
        }
    }

    /// This range with its high end moved to `key`, no further than the top key. The
    /// low end goes along when the high end passes it.
    pub fn with_high(self, key: u8) -> Self {
        let high = key.min(TOP_KEY);
        Self {
            low: self.low.min(high),
            high,
        }
    }
}

/// A run of velocities as MIDI numbers them, `0` to `127`, softest to hardest, both ends
/// included: never out of order, and reaching above `0`. It is how a sample file states
/// the velocities it answers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MidiVelocities {
    low: u8,
    high: u8,
}

impl MidiVelocities {
    /// The velocities from `low` to `high`, unless they are out of order, past `127`,
    /// or no velocity at all.
    pub const fn new(low: u8, high: u8) -> Option<Self> {
        if low <= high && high <= 127 && high > 0 {
            Some(Self { low, high })
        } else {
            None
        }
    }

    pub const fn low(self) -> u8 {
        self.low
    }

    pub const fn high(self) -> u8 {
        self.high
    }
}

impl From<MidiVelocities> for VelocityRange {
    /// Every velocity a note struck at one of the stated MIDI velocities has. A MIDI
    /// velocity is that many 127ths of full, and the nearest one to any velocity is the
    /// one it stands for, so the range reaches halfway to the MIDI velocity on either
    /// side: layers a file states side by side meet, and every velocity is in one. The
    /// softest a file states reaches down to silence, and the hardest up to full.
    fn from(stated: MidiVelocities) -> Self {
        let halfway = |from: u8, by: f32| (f32::from(from) + by) / 127.0;
        Self {
            low: if stated.low <= 1 {
                0.0
            } else {
                halfway(stated.low, -0.5)
            },
            high: if stated.high >= 127 {
                1.0
            } else {
                halfway(stated.high, 0.5)
            },
        }
    }
}

/// A run of velocities from `0.0` to `1.0`, softest to hardest: never out of order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VelocityRange {
    low: f32,
    high: f32,
}

impl VelocityRange {
    /// Every velocity.
    pub const ALL: Self = Self {
        low: 0.0,
        high: 1.0,
    };

    /// The velocities from `low` to `high`, unless they are out of order or outside
    /// `0.0..=1.0`.
    pub fn new(low: f32, high: f32) -> Option<Self> {
        let whole = (0.0..=1.0).contains(&low) && (low..=1.0).contains(&high);
        whole.then_some(Self { low, high })
    }

    #[inline]
    pub const fn low(self) -> f32 {
        self.low
    }

    #[inline]
    pub const fn high(self) -> f32 {
        self.high
    }

    /// Whether a note struck at `velocity` falls here. A range ends just short of its
    /// high end, so that two ranges that meet share no velocity, unless it reaches
    /// full. A range of one velocity answers to that velocity.
    pub fn contains(self, velocity: f32) -> bool {
        if !velocity.is_finite() {
            return false;
        }
        let velocity = velocity.clamp(0.0, 1.0);
        if (self.high - self.low).abs() <= 1e-6 {
            return (velocity - self.low).abs() <= 1e-5;
        }
        let below_high = if self.high >= 1.0 - 1e-5 {
            velocity <= 1.0
        } else {
            velocity < self.high
        };
        velocity >= self.low && below_high
    }

    /// This range with its low end moved to `velocity`, held within `0.0..=1.0`; a
    /// velocity that is not a number is silence. The high end goes along when the low
    /// end passes it.
    pub fn with_low(self, velocity: f32) -> Self {
        let low = cadence_dsp::finite::sanitize_unit(velocity);
        Self {
            low,
            high: self.high.max(low),
        }
    }

    /// This range with its high end moved to `velocity`, held within `0.0..=1.0`; a
    /// velocity that is not a number is full. The low end goes along when the high end
    /// passes it.
    pub fn with_high(self, velocity: f32) -> Self {
        let high = if velocity.is_finite() {
            velocity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        Self {
            low: self.low.min(high),
            high,
        }
    }
}

/// One of the groups whose zones cut one another off: a hat closing over an open hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChokeGroup(NonZeroU8);

impl ChokeGroup {
    /// How many groups there are.
    pub const COUNT: u8 = 8;

    /// Group `number`, counted from one, unless there is no such group.
    pub const fn new(number: u8) -> Option<Self> {
        match NonZeroU8::new(number) {
            Some(number) if number.get() <= Self::COUNT => Some(Self(number)),
            _ => None,
        }
    }

    /// Its number, counted from one.
    #[inline]
    pub const fn number(self) -> u8 {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_range_is_in_order_and_stops_at_the_top_key() {
        assert_eq!(KeyRange::new(36, 35), None);
        assert_eq!(KeyRange::new(0, 128), None);
        assert_eq!(KeyRange::only(128), None);
        assert_eq!(KeyRange::nearest(128), KeyRange::only(TOP_KEY).unwrap());
        assert_eq!(KeyRange::nearest(36), KeyRange::only(36).unwrap());
        assert_eq!(KeyRange::new(0, TOP_KEY), Some(KeyRange::ALL));
        assert!(KeyRange::ALL.is_all() && !KeyRange::ALL.is_one_key());

        let pad = KeyRange::only(36).unwrap();
        assert!(pad.is_one_key() && !pad.is_all());
        assert!(pad.contains(36) && !pad.contains(35) && !pad.contains(37));

        let split = KeyRange::new(24, 59).unwrap();
        assert_eq!((split.low(), split.high()), (24, 59));
        assert!(split.contains(24) && split.contains(59) && !split.contains(60));
    }

    #[test]
    fn an_end_of_a_key_range_carries_the_other_when_it_passes_it() {
        let split = KeyRange::new(24, 59).unwrap();
        assert_eq!(split.with_low(40), KeyRange::new(40, 59).unwrap());
        assert_eq!(split.with_low(72), KeyRange::only(72).unwrap());
        assert_eq!(split.with_high(30), KeyRange::new(24, 30).unwrap());
        assert_eq!(split.with_high(12), KeyRange::only(12).unwrap());
        assert_eq!(split.with_high(200), KeyRange::new(24, TOP_KEY).unwrap());
        assert_eq!(split.with_low(200), KeyRange::only(TOP_KEY).unwrap());
    }

    #[test]
    fn a_velocity_range_is_in_order_between_silence_and_full() {
        assert_eq!(VelocityRange::new(0.0, 1.0), Some(VelocityRange::ALL));
        for (low, high) in [
            (0.6, 0.4),
            (-0.1, 1.0),
            (0.0, 1.1),
            (f32::NAN, 1.0),
            (0.0, f32::NAN),
        ] {
            assert_eq!(VelocityRange::new(low, high), None, "{low} {high}");
        }
        let soft = VelocityRange::new(0.0, 0.5).unwrap();
        assert_eq!(soft.with_low(0.75), VelocityRange::new(0.75, 0.75).unwrap());
        assert_eq!(soft.with_high(2.0), VelocityRange::ALL);
        assert_eq!(soft.with_high(f32::NAN), VelocityRange::ALL);
        let hard = VelocityRange::new(0.5, 1.0).unwrap();
        assert_eq!(hard.with_low(f32::NAN), VelocityRange::ALL);
        assert_eq!(
            hard.with_high(0.25),
            VelocityRange::new(0.25, 0.25).unwrap()
        );
    }

    #[test]
    fn two_velocity_ranges_that_meet_share_no_velocity() {
        let soft = VelocityRange::new(0.0, 0.5).unwrap();
        let hard = VelocityRange::new(0.5, 1.0).unwrap();
        for velocity in [0.0, 0.25, 0.499] {
            assert!(
                soft.contains(velocity) && !hard.contains(velocity),
                "{velocity}"
            );
        }
        for velocity in [0.5, 0.75, 1.0] {
            assert!(
                !soft.contains(velocity) && hard.contains(velocity),
                "{velocity}"
            );
        }
        // Harder than full is full; what is not a number strikes nothing.
        assert!(hard.contains(1.5) && soft.contains(-1.0));
        assert!(!VelocityRange::ALL.contains(f32::NAN));
        // A range of one velocity answers to it.
        let one = VelocityRange::new(0.5, 0.5).unwrap();
        assert!(one.contains(0.5) && !one.contains(0.51));
    }

    #[test]
    fn a_sample_files_velocities_reach_to_silence_and_to_full() {
        let range = |low, high| MidiVelocities::new(low, high).map(VelocityRange::from);
        assert_eq!(range(1, 127), Some(VelocityRange::ALL));
        assert_eq!(range(0, 127), Some(VelocityRange::ALL));
        let middle = range(64, 100).unwrap();
        assert_eq!((middle.low(), middle.high()), (63.5 / 127.0, 100.5 / 127.0));
        for (low, high) in [(100, 64), (0, 0), (1, 128)] {
            assert_eq!(MidiVelocities::new(low, high), None, "{low} {high}");
        }
        let stated = MidiVelocities::new(5, 120).unwrap();
        assert_eq!((stated.low(), stated.high()), (5, 120));
    }

    #[test]
    fn a_layer_a_file_states_answers_every_velocity_it_names_and_no_other() {
        // Layers side by side, one of them a single velocity, as a file states them.
        let layers = [(1, 40), (41, 41), (42, 126), (127, 127)];
        let ranges = layers.map(|(low, high)| {
            let stated = MidiVelocities::new(low, high).unwrap();
            ((low, high), VelocityRange::from(stated))
        });
        for midi in 0..=127u8 {
            let velocity = f32::from(midi) / 127.0;
            let answering = ranges.iter().filter(|(_, range)| range.contains(velocity));
            let answering: Vec<_> = answering.map(|&(stated, _)| stated).collect();
            // Silence answers the softest layer, which reaches down to it.
            let named = |&&((low, high), _): &&_| (low..=high).contains(&midi.max(1));
            let named: Vec<_> = ranges
                .iter()
                .filter(named)
                .map(|&(stated, _)| stated)
                .collect();
            assert_eq!(answering, named, "MIDI velocity {midi}");
            assert_eq!(answering.len(), 1, "MIDI velocity {midi}");
        }
    }

    #[test]
    fn there_are_so_many_choke_groups_counted_from_one() {
        assert_eq!(ChokeGroup::new(0), None);
        assert_eq!(ChokeGroup::new(ChokeGroup::COUNT + 1), None);
        assert_eq!(ChokeGroup::new(1).map(ChokeGroup::number), Some(1));
        assert_eq!(
            ChokeGroup::new(ChokeGroup::COUNT).map(ChokeGroup::number),
            Some(8)
        );
    }
}
