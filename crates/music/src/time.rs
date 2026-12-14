//! Musical time: ticks and steps, meters, durations as text, and how a song ends.
use std::fmt;
use std::str::FromStr;

/// Exact rational quarter-note pulse resolution (`960 PPQ`: divisible by 2, 3, 4, 5, 6, 8, 10, 12, 16, 24, 32).
pub const TICKS_PER_BEAT: u32 = 960;
/// Exact rational ticks per 16th-note step (`TICKS_PER_BEAT / 4 = 240`).
pub const TICKS_PER_STEP: u32 = TICKS_PER_BEAT / 4;
pub const MAX_STEPS_PER_BAR: usize = 64;

/// Format an exact `960 PPQ` tick duration as a concise musical note-value badge
/// (e.g. `"1/4"`, `"3/16"`, `"1/12T"`, `"1/20Q"`, or `"{ticks}t"`).
pub fn format_tick_duration(ticks: u32) -> String {
    const WHOLE: u32 = TICKS_PER_BEAT * 4;
    const DOTTED_HALF: u32 = TICKS_PER_BEAT * 3;
    const HALF: u32 = TICKS_PER_BEAT * 2;
    const DOTTED_QUARTER: u32 = (TICKS_PER_BEAT * 3) / 2;
    const QUARTER: u32 = TICKS_PER_BEAT;
    const DOTTED_EIGHTH: u32 = TICKS_PER_STEP * 3;
    const QUARTER_TRIPLET: u32 = (TICKS_PER_BEAT * 2) / 3;
    const EIGHTH: u32 = TICKS_PER_STEP * 2;
    const DOTTED_SIXTEENTH: u32 = (TICKS_PER_STEP * 3) / 2;
    const EIGHTH_TRIPLET: u32 = TICKS_PER_BEAT / 3;
    const SIXTEENTH: u32 = TICKS_PER_STEP;
    const QUINTUPLET_20: u32 = TICKS_PER_BEAT / 5;
    const SIXTEENTH_TRIPLET: u32 = TICKS_PER_BEAT / 6;
    const THIRTY_SECOND: u32 = TICKS_PER_STEP / 2;
    const QUINTUPLET_40: u32 = TICKS_PER_BEAT / 10;

    match ticks {
        WHOLE => "1/1".to_string(),
        DOTTED_HALF => "3/4".to_string(),
        HALF => "1/2".to_string(),
        DOTTED_QUARTER => "3/8".to_string(),
        QUARTER => "1/4".to_string(),
        DOTTED_EIGHTH => "3/16".to_string(),
        QUARTER_TRIPLET => "1/6T".to_string(),
        EIGHTH => "1/8".to_string(),
        DOTTED_SIXTEENTH => "3/32".to_string(),
        EIGHTH_TRIPLET => "1/12T".to_string(),
        SIXTEENTH => "1/16".to_string(),
        QUINTUPLET_20 => "1/20Q".to_string(),
        SIXTEENTH_TRIPLET => "1/24T".to_string(),
        THIRTY_SECOND => "1/32".to_string(),
        QUINTUPLET_40 => "1/40Q".to_string(),
        other => format!("{other}t"),
    }
}

/// A meter: so many beats to the bar, each a half, quarter, eighth or sixteenth note.
/// A bar is no longer than [`MAX_STEPS_PER_BAR`] sixteenth-note steps.
///
/// A meter in eighths with six, nine, twelve or more beats in threes is compound: its
/// beats are felt as dotted quarters, six steps each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSignature {
    numerator: u8,
    denominator: u8,
}

/// Why two numbers, or a text, are no meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAMeter {
    /// The beat is not a half, quarter, eighth or sixteenth note.
    Beat,
    /// There are no beats to the bar, or more than [`TimeSignature::MOST_BEATS`].
    Count,
    /// A bar would be longer than [`MAX_STEPS_PER_BAR`] steps.
    TooLong,
    /// The text is not two numbers with a stroke between them.
    Unreadable,
}

impl fmt::Display for NotAMeter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Beat => f.write_str("a meter's beat is a 2, 4, 8 or 16"),
            Self::Count => write!(f, "a meter has 1 to {} beats", TimeSignature::MOST_BEATS),
            Self::TooLong => write!(f, "a bar is at most {MAX_STEPS_PER_BAR} steps"),
            Self::Unreadable => f.write_str("a meter is written N/D, as 4/4, 6/8 or 7/8"),
        }
    }
}

impl std::error::Error for NotAMeter {}

impl Default for TimeSignature {
    fn default() -> Self {
        Self::COMMON
    }
}

impl TimeSignature {
    pub const MOST_BEATS: u8 = 32;
    pub const COMMON: Self = Self::preset(4, 4);

    /// The meters a hand steps through, in order.
    pub const PRESETS: [Self; 14] = [
        Self::preset(2, 4),
        Self::preset(3, 4),
        Self::preset(4, 4),
        Self::preset(5, 4),
        Self::preset(6, 4),
        Self::preset(7, 4),
        Self::preset(3, 8),
        Self::preset(5, 8),
        Self::preset(6, 8),
        Self::preset(7, 8),
        Self::preset(9, 8),
        Self::preset(12, 8),
        Self::preset(7, 16),
        Self::preset(11, 16),
    ];

    const fn preset(numerator: u8, denominator: u8) -> Self {
        match Self::new(numerator, denominator) {
            Ok(meter) => meter,
            Err(_) => panic!("a preset is a meter"),
        }
    }

    pub const fn new(numerator: u8, denominator: u8) -> Result<Self, NotAMeter> {
        if !matches!(denominator, 2 | 4 | 8 | 16) {
            return Err(NotAMeter::Beat);
        }
        if numerator == 0 || numerator > Self::MOST_BEATS {
            return Err(NotAMeter::Count);
        }
        let meter = Self {
            numerator,
            denominator,
        };
        if meter.steps_per_bar() > MAX_STEPS_PER_BAR {
            return Err(NotAMeter::TooLong);
        }
        Ok(meter)
    }

    pub const fn numerator(self) -> u8 {
        self.numerator
    }

    pub const fn denominator(self) -> u8 {
        self.denominator
    }

    /// How many sixteenth-note steps the note that is counted lasts.
    const fn steps_per_count(self) -> usize {
        16 / self.denominator as usize
    }

    /// How many sixteenth-note steps a bar is.
    pub const fn steps_per_bar(self) -> usize {
        self.numerator as usize * self.steps_per_count()
    }

    /// Whether its beats are felt in threes: six, nine, twelve or more eighths.
    pub const fn is_compound(self) -> bool {
        self.denominator == 8 && self.numerator >= 6 && self.numerator.is_multiple_of(3)
    }

    /// How many sixteenth-note steps a beat is, as it is felt: six in a compound meter.
    pub const fn steps_per_beat(self) -> usize {
        if self.is_compound() {
            6
        } else {
            self.steps_per_count()
        }
    }

    /// How many beats are felt in a bar.
    pub const fn beats_per_bar(self) -> usize {
        self.steps_per_bar() / self.steps_per_beat()
    }

    /// The next of the meters a hand steps through, or the one before when `delta` is
    /// below zero. A meter that is none of them steps from the first as long.
    pub fn cycle(self, delta: i8) -> Self {
        let listed = Self::PRESETS.iter().position(|&preset| preset == self);
        let from = listed.unwrap_or_else(|| {
            let as_long = |preset: &Self| preset.steps_per_bar() >= self.steps_per_bar();
            Self::PRESETS.iter().position(as_long).unwrap_or(0)
        });
        let next = from as isize + isize::from(delta);
        Self::PRESETS[next.rem_euclid(Self::PRESETS.len() as isize) as usize]
    }
}

impl fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

impl FromStr for TimeSignature {
    type Err = NotAMeter;

    fn from_str(text: &str) -> Result<Self, NotAMeter> {
        let (numerator, denominator) = text.split_once('/').ok_or(NotAMeter::Unreadable)?;
        let number = |text: &str| text.trim().parse().map_err(|_| NotAMeter::Unreadable);
        Self::new(number(numerator)?, number(denominator)?)
    }
}

cadence_notation::define_choice_enum! {
    /// What song playback does at the end of the arrangement.
    ///
    /// Note on `EndRule::Stop`: when song transport reaches the end of the arrangement,
    /// transport halts (`playing = false`) and active sequencer/one-shot voices enter a
    /// click-free fast release rather than ringing unboundedly past the stopped transport.
    #[derive(Default)]
    pub enum EndRule [array] {
        /// Return to the start.
        #[default]
        Loop => ("loop", "loop"),
        /// Stop and return to the start.
        Stop => ("stop", "stop"),
        /// Keep the clock running past the end; nothing authored plays there.
        Continue => ("continue", "continue"),
    }
}

/// What a length written as a bare number counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultUnit {
    Bars,
    Steps,
}

/// Why a text is no length of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotADuration {
    /// There is no whole number to read.
    Count,
    /// The number is followed by something that is not steps, beats or bars.
    Unit,
    /// More steps than can be counted.
    TooLong,
}

impl fmt::Display for NotADuration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Count => f.write_str("a length is a whole number of steps, beats or bars"),
            Self::Unit => f.write_str("a length is counted in steps, beats or bars"),
            Self::TooLong => f.write_str("a length that long cannot be counted"),
        }
    }
}

impl std::error::Error for NotADuration {}

/// The steps a length written in steps, beats or bars lasts in a meter: `16s`,
/// `16 steps`, `3 beats`, `2b`, `2 bars`. A bare number counts `bare`.
pub fn parse_duration(
    text: &str,
    meter: TimeSignature,
    bare: DefaultUnit,
) -> Result<u64, NotADuration> {
    let text = text.trim().to_ascii_lowercase();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (count, unit) = text.split_at(digits);
    let count: u64 = count.parse().map_err(|_| match digits {
        0 => NotADuration::Count,
        _ => NotADuration::TooLong,
    })?;
    let steps = match (unit.trim(), bare) {
        ("", DefaultUnit::Steps) | ("s" | "step" | "steps", _) => 1,
        ("beat" | "beats", _) => meter.steps_per_beat(),
        ("", DefaultUnit::Bars) | ("b" | "bar" | "bars", _) => meter.steps_per_bar(),
        _ => return Err(NotADuration::Unit),
    };
    count.checked_mul(steps as u64).ok_or(NotADuration::TooLong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meter_is_a_count_of_beats_that_fit_a_bar() {
        let seven_eight = TimeSignature::new(7, 8).unwrap();
        assert_eq!((seven_eight.numerator(), seven_eight.denominator()), (7, 8));
        assert_eq!(TimeSignature::default(), TimeSignature::new(4, 4).unwrap());
        assert_eq!(TimeSignature::new(4, 3), Err(NotAMeter::Beat));
        assert_eq!(TimeSignature::new(4, 32), Err(NotAMeter::Beat));
        assert_eq!(TimeSignature::new(0, 4), Err(NotAMeter::Count));
        assert_eq!(TimeSignature::new(33, 16), Err(NotAMeter::Count));
        assert_eq!(TimeSignature::new(17, 4), Err(NotAMeter::TooLong));
        assert_eq!(TimeSignature::new(9, 2), Err(NotAMeter::TooLong));
        assert!(TimeSignature::new(16, 4).is_ok() && TimeSignature::new(32, 8).is_ok());
    }

    #[test]
    fn a_meter_counts_its_steps_and_feels_compound_beats_in_threes() {
        let cases = [
            (4, 4, 16, 4, 4, false),
            (3, 4, 12, 4, 3, false),
            (5, 4, 20, 4, 5, false),
            (2, 2, 16, 8, 2, false),
            (3, 8, 6, 2, 3, false),
            (5, 8, 10, 2, 5, false),
            (6, 8, 12, 6, 2, true),
            (7, 8, 14, 2, 7, false),
            (9, 8, 18, 6, 3, true),
            (12, 8, 24, 6, 4, true),
            (7, 16, 7, 1, 7, false),
            (11, 16, 11, 1, 11, false),
        ];
        for (numerator, denominator, bar, beat, beats, compound) in cases {
            let meter = TimeSignature::new(numerator, denominator).unwrap();
            assert_eq!(meter.steps_per_bar(), bar, "{meter}");
            assert_eq!(meter.steps_per_beat(), beat, "{meter}");
            assert_eq!(meter.beats_per_bar(), beats, "{meter}");
            assert_eq!(meter.is_compound(), compound, "{meter}");
            assert_eq!(meter.to_string().parse(), Ok(meter));
        }
    }

    #[test]
    fn a_meter_is_read_as_two_numbers_and_a_stroke() {
        let read = |text: &str| text.parse::<TimeSignature>();
        assert_eq!(read(" 6 / 8 "), TimeSignature::new(6, 8));
        assert_eq!(read("4/3"), Err(NotAMeter::Beat));
        for text in ["", "4", "four/four", "4/", "4/4/4", "-4/4"] {
            assert_eq!(read(text), Err(NotAMeter::Unreadable), "{text}");
        }
    }

    #[test]
    fn stepping_goes_round_the_listed_meters() {
        let meter = |numerator, denominator| TimeSignature::new(numerator, denominator).unwrap();
        assert_eq!(meter(4, 4).cycle(1), meter(5, 4));
        assert_eq!(meter(2, 4).cycle(-1), meter(11, 16));
        assert_eq!(meter(11, 16).cycle(1), meter(2, 4));
        // One that is not listed steps from the first listed that is as long.
        assert_eq!(meter(13, 16).cycle(1), meter(5, 4));
        assert_eq!(meter(32, 8).cycle(1), meter(3, 4));
    }

    #[test]
    fn a_length_is_a_count_of_steps_beats_or_bars_in_a_meter() {
        let six_eight = TimeSignature::new(6, 8).unwrap();
        let read = |text, bare| parse_duration(text, six_eight, bare);
        assert_eq!(read("4", DefaultUnit::Bars), Ok(48));
        assert_eq!(read("4", DefaultUnit::Steps), Ok(4));
        assert_eq!(read("2b", DefaultUnit::Steps), Ok(24));
        assert_eq!(read(" 2 Bars ", DefaultUnit::Steps), Ok(24));
        assert_eq!(read("8s", DefaultUnit::Bars), Ok(8));
        assert_eq!(read("16 steps", DefaultUnit::Bars), Ok(16));
        assert_eq!(read("3 beats", DefaultUnit::Bars), Ok(18));
        assert_eq!(read("0", DefaultUnit::Bars), Ok(0));
        let common = TimeSignature::COMMON;
        assert_eq!(parse_duration("3 beats", common, DefaultUnit::Bars), Ok(12));

        assert_eq!(read("", DefaultUnit::Bars), Err(NotADuration::Count));
        assert_eq!(read("bars", DefaultUnit::Bars), Err(NotADuration::Count));
        assert_eq!(read("-4", DefaultUnit::Bars), Err(NotADuration::Count));
        assert_eq!(read("4widgets", DefaultUnit::Bars), Err(NotADuration::Unit));
        assert_eq!(read("4.5 bars", DefaultUnit::Bars), Err(NotADuration::Unit));
        let most = "18446744073709551615";
        let (bars, tenfold) = (format!("{most}b"), format!("{most}0"));
        assert_eq!(read(&bars, DefaultUnit::Bars), Err(NotADuration::TooLong));
        assert_eq!(
            read(&tenfold, DefaultUnit::Bars),
            Err(NotADuration::TooLong)
        );
        assert_eq!(read(most, DefaultUnit::Steps), Ok(u64::MAX));
    }

    #[test]
    fn a_tick_length_is_written_as_a_note_value() {
        assert_eq!(format_tick_duration(TICKS_PER_STEP), "1/16");
        assert_eq!(format_tick_duration(TICKS_PER_BEAT / 3), "1/12T");
        assert_eq!(format_tick_duration(TICKS_PER_BEAT * 4), "1/1");
        assert_eq!(format_tick_duration(7), "7t");
    }

    #[test]
    fn the_end_of_a_song_loops_stops_or_runs_on() {
        assert_eq!(EndRule::default(), EndRule::Loop);
        assert_eq!(EndRule::Loop.cycle(1), EndRule::Stop);
        assert_eq!(EndRule::Continue.cycle(1), EndRule::Loop);
        assert_eq!(EndRule::parse("continue"), Some(EndRule::Continue));
    }
}
