//! Filter grooves: the named patterns a pattern-controlled filter can follow, and the
//! bank of them a song plays with.
//!
//! A bank has 128 slots, the range of a 7-bit controller, and a filter's pattern
//! parameter names one. A slot the bank leaves empty plays the neutral pattern, one
//! pulse a step, and never the groove of a neighbouring slot.

use crate::steps::ONE;
use cadence_dsp::env::{CompiledFilterPattern, MAX_FILTER_ENV_STEPS};
use cadence_notation::name;
use cadence_notation::name::Name;
use cadence_notation::spec::{Refusal, Sequence, Span, Spec, Step};
use cadence_notation::unit::{self, Unit};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// How many slots a bank has.
pub const GROOVE_SLOTS: usize = 128;

/// The most steps a groove has.
pub const MAX_GROOVE_STEPS: usize = MAX_FILTER_ENV_STEPS;

/// The highest level a step triggers at.
pub const MAX_STEP_LEVEL: u8 = 127;

/// What a groove is called.
pub type GrooveName = Name<80>;

/// What the grooves of one sort are called together.
pub type GrooveCategory = Name<40>;

/// A slot of a bank, 0 to 127. It is written with two digits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GrooveSlot(u8);

impl GrooveSlot {
    pub const FIRST: Self = Self(0);
    pub const LAST: Self = Self((GROOVE_SLOTS - 1) as u8);

    /// The slot with this number, if a bank has one.
    pub const fn new(number: u8) -> Option<Self> {
        if (number as usize) < GROOVE_SLOTS {
            Some(Self(number))
        } else {
            None
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// The value of a pattern parameter that names this slot.
    pub const fn value(self) -> f32 {
        self.0 as f32
    }

    /// The slot a parameter's value names: the nearest there is.
    pub fn nearest(value: f32) -> Self {
        if value.is_finite() {
            Self(value.round().clamp(0.0, Self::LAST.value()) as u8)
        } else {
            Self::FIRST
        }
    }

    /// The slot `by` places on, or the end of the bank when that is nearer.
    fn moved(self, by: i32) -> Self {
        let to = i32::from(self.0).saturating_add(by);
        Self(to.clamp(0, i32::from(Self::LAST.0)) as u8)
    }
}

impl fmt::Display for GrooveSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}", self.0)
    }
}

/// How many steps of a groove fill a bar of four beats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StepsPerBar {
    Eight,
    #[default]
    Sixteen,
    ThirtyTwo,
}

impl StepsPerBar {
    pub const fn new(count: u8) -> Option<Self> {
        match count {
            8 => Some(Self::Eight),
            16 => Some(Self::Sixteen),
            32 => Some(Self::ThirtyTwo),
            _ => None,
        }
    }

    pub const fn get(self) -> u8 {
        match self {
            Self::Eight => 8,
            Self::Sixteen => 16,
            Self::ThirtyTwo => 32,
        }
    }
}

/// Why steps are not a groove, or why grooves are not a bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A groove of no steps, or of more than [`MAX_GROOVE_STEPS`]. This is how many.
    Steps(usize),
    /// A step triggering above [`MAX_STEP_LEVEL`]. This is which, counted from none.
    Level(usize),
    /// Two grooves in one slot.
    SlotTwice(GrooveSlot),
}

/// One groove: a run of steps, each a rest or a trigger at a level, kept in a slot of a
/// bank under a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterGroove {
    slot: GrooveSlot,
    name: GrooveName,
    category: GrooveCategory,
    steps_per_bar: StepsPerBar,
    smooth: bool,
    steps: Vec<u8>,
}

impl FilterGroove {
    /// A groove of these steps: from one to [`MAX_GROOVE_STEPS`] of them, each 0 for a
    /// rest or a level up to [`MAX_STEP_LEVEL`].
    pub fn new(
        slot: GrooveSlot,
        name: GrooveName,
        category: GrooveCategory,
        steps_per_bar: StepsPerBar,
        smooth: bool,
        steps: Vec<u8>,
    ) -> Result<Self, Refused> {
        if !(1..=MAX_GROOVE_STEPS).contains(&steps.len()) {
            return Err(Refused::Steps(steps.len()));
        }
        if let Some(loud) = steps.iter().position(|&level| level > MAX_STEP_LEVEL) {
            return Err(Refused::Level(loud));
        }
        Ok(Self {
            slot,
            name,
            category,
            steps_per_bar,
            smooth,
            steps,
        })
    }

    /// A pattern kept as a groove.
    pub fn from_pattern(
        slot: GrooveSlot,
        name: GrooveName,
        category: GrooveCategory,
        pattern: CompiledFilterPattern,
    ) -> Self {
        Self {
            slot,
            name,
            category,
            steps_per_bar: StepsPerBar::new(pattern.resolution).unwrap_or_default(),
            smooth: pattern.smooth_attack,
            steps: pattern
                .active_steps()
                .iter()
                .map(|&level| level.min(MAX_STEP_LEVEL))
                .collect(),
        }
    }

    /// What an empty slot plays.
    pub fn neutral(slot: GrooveSlot) -> Self {
        Self::from_pattern(
            slot,
            name!("Neutral Pulse"),
            name!("Neutral"),
            CompiledFilterPattern::neutral(),
        )
    }

    pub fn slot(&self) -> GrooveSlot {
        self.slot
    }

    pub fn name(&self) -> &GrooveName {
        &self.name
    }

    pub fn category(&self) -> &GrooveCategory {
        &self.category
    }

    pub fn steps_per_bar(&self) -> StepsPerBar {
        self.steps_per_bar
    }

    /// Whether the envelope slews from one step to the next, as a sweep does, in place
    /// of striking each step afresh.
    pub fn is_smooth(&self) -> bool {
        self.smooth
    }

    pub fn steps(&self) -> &[u8] {
        &self.steps
    }

    /// The pattern a filter follows when it plays this groove.
    pub fn pattern(&self) -> CompiledFilterPattern {
        let mut steps = [0; MAX_FILTER_ENV_STEPS];
        steps[..self.steps.len()].copy_from_slice(&self.steps);
        CompiledFilterPattern {
            resolution: self.steps_per_bar.get(),
            length: self.steps.len() as u8,
            smooth_attack: self.smooth,
            steps,
        }
    }

    /// The groove as a pattern parameter writes it: its slot, then its name.
    fn written(&self) -> String {
        format!("{} {}", self.slot, self.name)
    }
}

/// What the grooves of a bank come to as one number. Banks holding the same grooves
/// have the same fingerprint, so a song that keeps its bank's can tell when the bank
/// has changed since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BankFingerprint(u64);

impl fmt::Display for BankFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// Text that is not a fingerprint: anything but sixteen hexadecimal digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAFingerprint;

impl fmt::Display for NotAFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a groove bank's fingerprint is 16 hexadecimal digits")
    }
}

impl std::error::Error for NotAFingerprint {}

impl FromStr for BankFingerprint {
    type Err = NotAFingerprint;

    fn from_str(text: &str) -> Result<Self, NotAFingerprint> {
        if text.len() == 16 && text.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            u64::from_str_radix(text, 16)
                .map(Self)
                .map_err(|_| NotAFingerprint)
        } else {
            Err(NotAFingerprint)
        }
    }
}

/// The grooves a song plays with, at most one a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrooveBank {
    /// In slot order.
    grooves: Vec<FilterGroove>,
    /// The pattern of every slot up to the last one filled.
    patterns: Arc<[CompiledFilterPattern]>,
}

impl Default for GrooveBank {
    fn default() -> Self {
        Self::empty()
    }
}

impl GrooveBank {
    /// A bank with every slot empty.
    pub fn empty() -> Self {
        Self {
            grooves: Vec::new(),
            patterns: Arc::from([]),
        }
    }

    /// A bank of these grooves. Two grooves cannot share a slot.
    pub fn new(grooves: impl IntoIterator<Item = FilterGroove>) -> Result<Self, Refused> {
        let mut grooves: Vec<FilterGroove> = grooves.into_iter().collect();
        grooves.sort_by_key(FilterGroove::slot);
        let mut pairs = grooves.windows(2);
        if let Some(pair) = pairs.find(|pair| pair[0].slot == pair[1].slot) {
            return Err(Refused::SlotTwice(pair[0].slot));
        }
        let patterns = patterns_of(&grooves);
        Ok(Self { grooves, patterns })
    }

    /// Keeps a groove in its slot, in place of whatever the slot held.
    pub fn put(&mut self, groove: FilterGroove) {
        match self.position(groove.slot) {
            Ok(held) => self.grooves[held] = groove,
            Err(place) => self.grooves.insert(place, groove),
        }
        self.patterns = patterns_of(&self.grooves);
    }

    /// The lowest empty slot, unless the bank is full.
    pub fn free_slot(&self) -> Option<GrooveSlot> {
        let mut free = GrooveSlot::FIRST;
        for groove in &self.grooves {
            if groove.slot != free {
                break;
            }
            free = GrooveSlot::new(free.0 + 1)?;
        }
        Some(free)
    }

    pub fn len(&self) -> usize {
        self.grooves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.grooves.is_empty()
    }

    /// The grooves, in slot order.
    pub fn grooves(&self) -> &[FilterGroove] {
        &self.grooves
    }

    /// The groove kept in a slot.
    pub fn get(&self, slot: GrooveSlot) -> Option<&FilterGroove> {
        self.position(slot).ok().map(|held| &self.grooves[held])
    }

    /// What a slot plays: its groove, or the neutral one when it is empty.
    pub fn at(&self, slot: GrooveSlot) -> FilterGroove {
        self.get(slot)
            .cloned()
            .unwrap_or_else(|| FilterGroove::neutral(slot))
    }

    /// The pattern a slot plays.
    pub fn pattern(&self, slot: GrooveSlot) -> CompiledFilterPattern {
        CompiledFilterPattern::from_bank(&self.patterns, slot.get())
    }

    /// The pattern of every slot up to the last one filled, as the audio thread reads
    /// them: by slot number, without a lookup.
    pub fn patterns(&self) -> Arc<[CompiledFilterPattern]> {
        Arc::clone(&self.patterns)
    }

    pub fn fingerprint(&self) -> BankFingerprint {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = OFFSET;
        let mut mix = |bytes: &[u8]| {
            for &byte in bytes {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(PRIME);
            }
        };
        mix(&(self.grooves.len() as u64).to_le_bytes());
        for groove in &self.grooves {
            mix(&[
                groove.slot.get(),
                groove.steps_per_bar.get(),
                u8::from(groove.smooth),
            ]);
            for text in [groove.name.as_str(), groove.category.as_str()] {
                mix(&(text.len() as u32).to_le_bytes());
                mix(text.as_bytes());
            }
            mix(&(groove.steps.len() as u32).to_le_bytes());
            mix(&groove.steps);
        }
        BankFingerprint(hash)
    }

    /// What a filter's pattern parameter may be when this bank fills the slots: written
    /// with a groove's name, and stepped from one groove the bank holds to the next.
    pub fn pattern_spec(&self) -> Spec<'_> {
        /// The slots there are, whichever bank fills them.
        const SLOTS: Spec<'static> = Spec::whole(
            GrooveSlot::FIRST.value(),
            GrooveSlot::LAST.value(),
            &unit::Plain::COUNT,
            ONE,
        );
        SLOTS.with_unit(
            self,
            Step::Along {
                order: self,
                fine: 1,
                coarse: 5,
            },
        )
    }

    /// Where a slot's groove is among the grooves, or where it would go.
    fn position(&self, slot: GrooveSlot) -> Result<usize, usize> {
        self.grooves.binary_search_by_key(&slot, FilterGroove::slot)
    }

    /// The slot `by` grooves on from `from`, stopping at the first and last groove. It
    /// never moves the other way: from an empty slot with no groove in the direction
    /// asked, it stays. An empty bank steps through the slots themselves.
    fn stepped(&self, from: GrooveSlot, by: i32) -> GrooveSlot {
        let Some(last) = self.grooves.len().checked_sub(1) else {
            return from.moved(by);
        };
        let distance = by.unsigned_abs() as usize;
        let to = match (self.position(from), by.signum()) {
            (_, 0) => return from,
            (Ok(held), 1) => held.saturating_add(distance),
            (Ok(held), _) => held.saturating_sub(distance),
            // From an empty slot, the first step lands on the neighbouring groove.
            (Err(gap), 1) if gap <= last => gap + (distance - 1),
            (Err(gap), -1) if gap > 0 => gap.saturating_sub(distance),
            (Err(_), _) => return from,
        };
        self.grooves[to.min(last)].slot
    }
}

fn patterns_of(grooves: &[FilterGroove]) -> Arc<[CompiledFilterPattern]> {
    let filled = grooves.last().map_or(0, |last| last.slot.index() + 1);
    let mut patterns = vec![CompiledFilterPattern::neutral(); filled];
    for groove in grooves {
        patterns[groove.slot.index()] = groove.pattern();
    }
    Arc::from(patterns)
}

impl GrooveSlot {
    const fn index(self) -> usize {
        self.0 as usize
    }
}

impl Unit for GrooveBank {
    fn write(&self, value: f32, _span: Span) -> String {
        self.at(GrooveSlot::nearest(value)).written()
    }

    /// A slot is read as it is written, its number and then what it plays; or from its
    /// number alone; or from the name of a groove, the one called exactly that, and
    /// failing that the first called that in other letter case; or else from part of a
    /// name, the first groove that has the text in its name, in whatever letter case.
    /// A name may begin with a number, so a number before other text is a slot only
    /// when that text is what the slot plays. Letter case is that of any script.
    fn read(&self, text: &str, _span: Span) -> Result<f32, Refusal> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Refusal::Unreadable);
        }
        let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
        let number = &text[..text.len() - rest.len()];
        let numbered = number.parse().ok().and_then(GrooveSlot::new);
        let sought = text.to_lowercase();
        let played = rest.trim().to_lowercase();
        let written = numbered.filter(|&slot| self.at(slot).name().to_lowercase() == played);
        let alone = numbered.filter(|_| rest.is_empty());
        let exactly = |groove: &&FilterGroove| groove.name() == text;
        let called = |groove: &&FilterGroove| groove.name().to_lowercase() == sought;
        let like = |groove: &&FilterGroove| groove.name().to_lowercase().contains(&sought);
        let named = |found: Option<&FilterGroove>| found.map(|groove| groove.slot);
        written
            .or(alone)
            .or_else(|| named(self.grooves.iter().find(exactly)))
            .or_else(|| named(self.grooves.iter().find(called)))
            .or_else(|| named(self.grooves.iter().find(like)))
            .map(GrooveSlot::value)
            .ok_or(Refusal::Unreadable)
    }

    fn hint(&self) -> &'static str {
        "a groove's number or name"
    }
}

impl Sequence for GrooveBank {
    /// The first and last groove the bank holds, or the first and last slot of an empty
    /// bank, which steps through the slots themselves.
    fn ends(&self) -> Span {
        let ends = self.grooves.first().zip(self.grooves.last());
        let (first, last) = ends.map_or((GrooveSlot::FIRST, GrooveSlot::LAST), |(first, last)| {
            (first.slot, last.slot)
        });
        Span::new(first.value(), last.value())
    }

    fn step(&self, from: f32, by: i32) -> f32 {
        self.stepped(GrooveSlot::nearest(from), by).value()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_notation::spec::laws;
    use cadence_notation::spec::{Direction, Stride};

    fn slot(number: u8) -> GrooveSlot {
        GrooveSlot::new(number).unwrap()
    }

    fn groove(number: u8, name: &str, steps_per_bar: u8, steps: &[u8]) -> FilterGroove {
        FilterGroove::new(
            slot(number),
            GrooveName::new(name).unwrap(),
            name!("External"),
            StepsPerBar::new(steps_per_bar).unwrap(),
            number % 2 == 1,
            steps.to_vec(),
        )
        .unwrap()
    }

    /// Fifty-five grooves in the first slots and one far up the bank.
    fn sparse() -> GrooveBank {
        let low = (0..55).map(|number| {
            let steps_per_bar = if number % 3 == 0 { 32 } else { 16 };
            groove(
                number,
                "Custom",
                steps_per_bar,
                &[127, 0, 90, 0, 110, 0, 75, 0],
            )
        });
        GrooveBank::new(low.chain([groove(120, "High", 8, &[30, 80, 127, 60])])).unwrap()
    }

    #[test]
    fn a_bank_has_128_slots() {
        assert_eq!(GrooveSlot::new(127), Some(GrooveSlot::LAST));
        assert_eq!(GrooveSlot::new(128), None);
        assert_eq!(GrooveSlot::nearest(41.6), slot(42));
        assert_eq!(GrooveSlot::nearest(-3.0), GrooveSlot::FIRST);
        assert_eq!(GrooveSlot::nearest(900.0), GrooveSlot::LAST);
        assert_eq!(GrooveSlot::nearest(f32::NAN), GrooveSlot::FIRST);
        assert_eq!(slot(7).to_string(), "07");
    }

    #[test]
    fn a_groove_has_steps_it_can_play() {
        let make = |steps: Vec<u8>| {
            FilterGroove::new(
                slot(3),
                name!("Any"),
                name!("Any"),
                StepsPerBar::Sixteen,
                false,
                steps,
            )
        };
        assert_eq!(make(Vec::new()), Err(Refused::Steps(0)));
        let long = MAX_GROOVE_STEPS + 1;
        assert_eq!(make(vec![0; long]), Err(Refused::Steps(long)));
        assert_eq!(make(vec![0, 128]), Err(Refused::Level(1)));
        let kept = make(vec![0, 127, 64]).unwrap();
        assert_eq!(kept.pattern().active_steps(), &[0, 127, 64]);
        assert_eq!(
            FilterGroove::from_pattern(slot(3), name!("Any"), name!("Any"), kept.pattern()),
            kept
        );
        assert_eq!(StepsPerBar::new(24), None);
    }

    #[test]
    fn an_empty_slot_plays_the_neutral_pattern() {
        let bank = GrooveBank::empty();
        assert!(bank.is_empty());
        for number in [0, 42, 127] {
            assert_eq!(bank.pattern(slot(number)), CompiledFilterPattern::neutral());
        }
        let neutral = bank.at(slot(12));
        assert_eq!(neutral.steps(), &[127]);
        assert_eq!(neutral.steps_per_bar(), StepsPerBar::Sixteen);
        assert_eq!(neutral.name().as_str(), "Neutral Pulse");

        let bank = sparse();
        assert_eq!(bank.len(), 56);
        assert_eq!(bank.pattern(slot(54)).length, 8);
        assert_eq!(bank.pattern(slot(55)), CompiledFilterPattern::neutral());
        assert_eq!(bank.pattern(slot(119)), CompiledFilterPattern::neutral());
        assert_eq!(bank.pattern(slot(120)).resolution, 8);
        assert_eq!(bank.pattern(slot(120)).active_steps(), &[30, 80, 127, 60]);
        assert_eq!(bank.patterns().len(), 121);
    }

    #[test]
    fn a_slot_holds_one_groove() {
        let twice = [
            FilterGroove::neutral(slot(3)),
            FilterGroove::neutral(slot(3)),
        ];
        assert_eq!(GrooveBank::new(twice), Err(Refused::SlotTwice(slot(3))));

        let mut bank = sparse();
        assert_eq!(bank.free_slot(), Some(slot(55)));
        bank.put(FilterGroove::neutral(slot(55)));
        assert_eq!(bank.len(), 57);
        assert_eq!(bank.free_slot(), Some(slot(56)));
        bank.put(groove(120, "Higher", 16, &[1, 2]));
        assert_eq!(bank.len(), 57);
        assert_eq!(bank.get(slot(120)).unwrap().name().as_str(), "Higher");
        assert_eq!(bank.pattern(slot(120)).active_steps(), &[1, 2]);

        let full = GrooveBank::new((0..128).map(|number| FilterGroove::neutral(slot(number))));
        assert_eq!(full.unwrap().free_slot(), None);
    }

    #[test]
    fn stepping_goes_from_groove_to_groove() {
        let bank = sparse();
        let step = |from: u8, by: i32| bank.step(f32::from(from), by);
        // Over the empty slots between 54 and 120.
        assert_eq!(step(54, 1), 120.0);
        assert_eq!(step(120, -1), 54.0);
        // From an empty slot to the neighbouring groove.
        assert_eq!(step(80, 1), 120.0);
        assert_eq!(step(80, -1), 54.0);
        assert_eq!(step(80, 0), 80.0);
        // And no further than the first and last.
        assert_eq!(step(2, -5), 0.0);
        assert_eq!(step(120, 1), 120.0);
        // Never the other way: past the last groove or before the first, an empty
        // slot has no groove the way asked, and stays.
        assert_eq!(step(125, 1), 125.0);
        assert_eq!(step(125, -1), 120.0);
        let gapped = GrooveBank::new([
            groove(10, "Low", 16, &[127]),
            groove(20, "High", 16, &[127]),
        ]);
        let gapped = gapped.unwrap();
        let spec = gapped.pattern_spec();
        let nudged = |from: f32, direction| spec.nudge(from, direction, Stride::Fine);
        assert_eq!(nudged(25.0, Direction::Up), 25.0);
        assert_eq!(nudged(5.0, Direction::Down), 5.0);
        assert_eq!(nudged(5.0, Direction::Up), 10.0);
        assert_eq!(nudged(15.0, Direction::Up), 20.0);
        assert_eq!(nudged(15.0, Direction::Down), 10.0);
        assert_eq!(nudged(25.0, Direction::Down), 20.0);
        assert_eq!(gapped.step(25.0, 3), 25.0);
        assert_eq!(gapped.step(25.0, -3), 10.0);
        assert_eq!(gapped.ends(), Span::new(10.0, 20.0));

        let spec = bank.pattern_spec();
        assert_eq!(spec.nudge(10.0, Direction::Up, Stride::Fine), 11.0);
        assert_eq!(spec.nudge(10.0, Direction::Down, Stride::Coarse), 5.0);

        let empty = GrooveBank::empty();
        assert_eq!(empty.step(5.0, 1), 6.0);
        assert_eq!(empty.step(127.0, 1), 127.0);
        let slots = (GrooveSlot::FIRST.value(), GrooveSlot::LAST.value());
        assert_eq!(empty.ends(), Span::new(slots.0, slots.1));
    }

    #[test]
    fn a_pattern_parameter_keeps_the_rules_of_a_specification_whatever_the_bank_holds() {
        let gapped = GrooveBank::new([
            groove(10, "Low", 16, &[127]),
            groove(20, "High", 16, &[127]),
        ]);
        for bank in [GrooveBank::empty(), sparse(), gapped.unwrap()] {
            assert_eq!(laws::check(&bank.pattern_spec()), Ok(()), "{bank:?}");
        }
    }

    #[test]
    fn a_pattern_parameter_is_written_with_the_groove_it_names() {
        let bank = sparse();
        let spec = bank.pattern_spec();
        assert_eq!(spec.write(120.0), "120 High");
        assert_eq!(spec.write(7.0), "07 Custom");
        assert_eq!(spec.write(60.0), "60 Neutral Pulse");
        assert_eq!(spec.read("120 High"), Ok(120.0));
        assert_eq!(spec.read("high"), Ok(120.0));
        assert_eq!(spec.read("7"), Ok(7.0));
        assert!(spec.read("swell").is_err());
        // A slot no groove is in reads back as it is written, by its number.
        assert_eq!(spec.read("60 Neutral Pulse"), Ok(60.0));
        // A number before other text is the slot only when the text is what it plays.
        assert_eq!(spec.read("7 custom"), Ok(7.0));
        assert_eq!(spec.read(" 007  Custom "), Ok(7.0));
        assert!(spec.read("7 High").is_err());
        assert!(spec.read("12").is_ok_and(|slot| slot == 12.0));
        assert!(spec.read("999").is_err());
        // The groove called exactly what was typed comes before one that only has it
        // in its name.
        let mut named = sparse();
        named.put(groove(3, "Higher", 8, &[127]));
        assert_eq!(named.pattern_spec().read("high"), Ok(120.0));
        assert_eq!(named.pattern_spec().read("highe"), Ok(3.0));
    }

    #[test]
    fn a_groove_whose_name_begins_with_a_number_is_read_by_its_name() {
        let bank = GrooveBank::new([
            groove(3, "808 Pump", 16, &[127]),
            groove(9, "4 On The Floor", 16, &[127]),
            groove(20, "12 Velvet Arch", 16, &[127]),
            groove(30, "9", 16, &[127]),
        ])
        .unwrap();
        let spec = bank.pattern_spec();
        assert_eq!(laws::check(&spec), Ok(()));
        assert_eq!(spec.read("808 Pump"), Ok(3.0));
        assert_eq!(spec.read("808"), Ok(3.0));
        assert_eq!(spec.read("4 On The Floor"), Ok(9.0));
        assert_eq!(spec.read("4 on the"), Ok(9.0));
        assert_eq!(spec.read("12 Velvet Arch"), Ok(20.0));
        // As each is written, and by number alone.
        assert_eq!(spec.read("09 4 On The Floor"), Ok(9.0));
        assert_eq!(spec.read("20 12 Velvet Arch"), Ok(20.0));
        assert_eq!(spec.read("4"), Ok(4.0));
        assert_eq!(spec.read("12"), Ok(12.0));
        // A number alone is a slot, whatever a groove is called, and a groove called by
        // a number is read as it is written.
        assert_eq!(spec.read("9"), Ok(9.0));
        assert_eq!(spec.read("30 9"), Ok(30.0));
        assert_eq!(spec.read("09 4 on the floor"), Ok(9.0));
    }

    #[test]
    fn every_slot_reads_back_as_it_is_written_whatever_its_grooves_are_called() {
        // Grooves called what another slot writes, by a number that is another slot,
        // and alike but for their letter case.
        let bank = GrooveBank::new([
            groove(0, "127", 16, &[127]),
            groove(5, "Pump", 16, &[127]),
            groove(40, "05 Pump", 16, &[127]),
            groove(41, "pump", 16, &[127]),
            groove(42, "PUMP", 16, &[127]),
            groove(127, "0", 16, &[127]),
        ])
        .unwrap();
        let spec = bank.pattern_spec();
        assert_eq!(laws::check(&spec), Ok(()));
        for slot in 0..=127_u8 {
            let slot = f32::from(slot);
            assert_eq!(
                spec.read(&spec.write(slot)),
                Ok(slot),
                "{}",
                spec.write(slot)
            );
        }
        assert_eq!(spec.read("05 Pump"), Ok(5.0));
        assert_eq!(spec.read("40 05 Pump"), Ok(40.0));
        assert_eq!(spec.read("0"), Ok(0.0));
        assert_eq!(spec.read("127"), Ok(127.0));
        // The groove called exactly that, before one called that in other letter case.
        assert_eq!(spec.read("Pump"), Ok(5.0));
        assert_eq!(spec.read("pump"), Ok(41.0));
        assert_eq!(spec.read("PUMP"), Ok(42.0));
        assert_eq!(spec.read("pUMP"), Ok(5.0));
    }

    #[test]
    fn a_groove_is_read_by_its_name_in_whatever_letter_case_of_any_script() {
        let bank = GrooveBank::new([
            groove(3, "Über Pump", 16, &[127]),
            groove(9, "Волна", 16, &[127]),
        ])
        .unwrap();
        let spec = bank.pattern_spec();
        for (text, slot) in [
            ("über pump", 3.0),
            ("ÜBER PUMP", 3.0),
            ("03 über pump", 3.0),
            ("ÜBER", 3.0),
            ("волна", 9.0),
            ("ВОЛНА", 9.0),
            ("олн", 9.0),
        ] {
            assert_eq!(spec.read(text), Ok(slot), "{text}");
        }
    }

    #[test]
    fn a_fingerprint_tells_banks_apart_and_is_read_back_as_written() {
        let bank = sparse();
        let mut other = sparse();
        assert_eq!(bank.fingerprint(), other.fingerprint());
        other.put(groove(120, "Higher", 8, &[30, 80, 127, 60]));
        assert_ne!(bank.fingerprint(), other.fingerprint());

        let written = bank.fingerprint().to_string();
        assert_eq!(written.len(), 16);
        assert_eq!(written.parse(), Ok(bank.fingerprint()));
        assert_eq!("12ab".parse::<BankFingerprint>(), Err(NotAFingerprint));
        assert_eq!(
            "+123456789abcdef".parse::<BankFingerprint>(),
            Err(NotAFingerprint)
        );
    }
}
