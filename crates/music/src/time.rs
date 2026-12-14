//! Musical time: ticks and steps, meters, durations as text, and how a song ends.
use anyhow::{bail, ensure, Context, Result};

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

/// Musical meter in 16th-note step units (`denominator ∈ {2, 4, 8, 16}`,
/// `1 <= numerator <= 32`, `steps_per_bar <= MAX_STEPS_PER_BAR`).
///
/// Compound `/8` meters (`6/8`, `9/8`, `12/8`, ...) group beats by dotted quarter
/// (`6` sixteenth steps per beat); simple meters and odd `/8` meters (`3/8`, `5/8`, `7/8`)
/// group beats by `16 / denominator` steps per beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSignature {
    numerator: u8,
    denominator: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self::COMMON
    }
}

impl TimeSignature {
    pub const COMMON: Self = Self {
        numerator: 4,
        denominator: 4,
    };

    pub const PRESETS: [Self; 14] = [
        Self {
            numerator: 2,
            denominator: 4,
        },
        Self {
            numerator: 3,
            denominator: 4,
        },
        Self {
            numerator: 4,
            denominator: 4,
        },
        Self {
            numerator: 5,
            denominator: 4,
        },
        Self {
            numerator: 6,
            denominator: 4,
        },
        Self {
            numerator: 7,
            denominator: 4,
        },
        Self {
            numerator: 3,
            denominator: 8,
        },
        Self {
            numerator: 5,
            denominator: 8,
        },
        Self {
            numerator: 6,
            denominator: 8,
        },
        Self {
            numerator: 7,
            denominator: 8,
        },
        Self {
            numerator: 9,
            denominator: 8,
        },
        Self {
            numerator: 12,
            denominator: 8,
        },
        Self {
            numerator: 7,
            denominator: 16,
        },
        Self {
            numerator: 11,
            denominator: 16,
        },
    ];

    pub fn new(numerator: u8, denominator: u8) -> Result<Self> {
        ensure!(
            matches!(denominator, 2 | 4 | 8 | 16),
            "Time signature denominator must be 2, 4, 8, or 16, got {denominator}"
        );
        ensure!(
            (1..=32).contains(&numerator),
            "Time signature numerator must be 1..=32, got {numerator}"
        );
        let ts = Self {
            numerator,
            denominator,
        };
        let spb = ts.steps_per_bar();
        ensure!(
            (1..=MAX_STEPS_PER_BAR).contains(&spb),
            "Time signature {numerator}/{denominator} has {spb} steps/bar (max {MAX_STEPS_PER_BAR})"
        );
        Ok(ts)
    }

    #[inline]
    pub const fn numerator(self) -> u8 {
        self.numerator
    }

    #[inline]
    pub const fn denominator(self) -> u8 {
        self.denominator
    }

    pub fn validate(self) -> Result<()> {
        Self::new(self.numerator, self.denominator).map(|_| ())
    }

    /// Number of 16th-note steps in one full bar.
    #[inline]
    pub const fn steps_per_bar(self) -> usize {
        let unit = match self.denominator {
            2 => 8,
            4 => 4,
            8 => 2,
            16 => 1,
            _ => 4,
        };
        (self.numerator as usize) * unit
    }

    /// True for compound `/8` meters (`6/8`, `9/8`, `12/8`, ...).
    #[inline]
    pub const fn is_compound(self) -> bool {
        self.denominator == 8 && self.numerator >= 6 && self.numerator.is_multiple_of(3)
    }

    /// Number of 16th-note steps per musical beat (`6` for compound `/8`, else `16 / denominator`).
    #[inline]
    pub const fn steps_per_beat(self) -> usize {
        if self.is_compound() {
            6
        } else {
            match self.denominator {
                2 => 8,
                4 => 4,
                8 => 2,
                16 => 1,
                _ => 4,
            }
        }
    }

    /// Number of musical beats in one full bar (`steps_per_bar / steps_per_beat`).
    #[inline]
    pub const fn beats_per_bar(self) -> usize {
        self.steps_per_bar() / self.steps_per_beat()
    }

    pub fn label(self) -> String {
        format!("{}/{}", self.numerator, self.denominator)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        let (num_str, den_str) = trimmed.split_once('/').ok_or_else(|| {
            anyhow::anyhow!("Time signature must look like N/D (e.g. 4/4, 3/4, 6/8, 7/8)")
        })?;
        let numerator: u8 = num_str
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid time signature numerator '{num_str}'"))?;
        let denominator: u8 = den_str
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid time signature denominator '{den_str}'"))?;
        Self::new(numerator, denominator)
    }

    /// Step through common musical meter presets (`delta = -1` or `+1`).
    pub fn cycle(self, delta: i8) -> Self {
        let pos = Self::PRESETS
            .iter()
            .position(|&ts| ts == self)
            .map(|i| i as isize)
            .unwrap_or_else(|| {
                let spb = self.steps_per_bar();
                Self::PRESETS
                    .iter()
                    .position(|ts| ts.steps_per_bar() >= spb)
                    .unwrap_or(0) as isize
            });
        let next = (pos + isize::from(delta)).rem_euclid(Self::PRESETS.len() as isize) as usize;
        Self::PRESETS[next]
    }
}

impl std::fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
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

impl EndRule {
    pub fn is_loop(&self) -> bool {
        *self == EndRule::Loop
    }

    /// The next rule, for a key that cycles them.
    pub fn next(self) -> Self {
        self.cycle(1)
    }
}

/// Default unit assumed when a musical duration string contains only a bare integer (e.g. `"4"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultUnit {
    Bars,
    Steps,
}

/// Parse a musical duration such as `"4"`, `"16s"`, `"16 steps"`, `"2b"`, `"2 bars"`,
/// or `"3 beats"` into 16th-note steps using `steps_per_bar` (using 4 steps per beat
/// when `beats` is specified; use [`parse_duration_in_meter`] for compound meters).
pub fn parse_duration_in(text: &str, steps_per_bar: u32, default_unit: DefaultUnit) -> Result<u64> {
    parse_duration_with_units(text, u64::from(steps_per_bar.max(1)), 4, default_unit)
}

/// Parse a musical duration against an explicit [`TimeSignature`] (supporting compound
/// beat lengths such as 6/8 alongside `steps` and `bars`).
pub fn parse_duration_in_meter(
    text: &str,
    meter: TimeSignature,
    default_unit: DefaultUnit,
) -> Result<u64> {
    parse_duration_with_units(
        text,
        meter.steps_per_bar() as u64,
        meter.steps_per_beat() as u64,
        default_unit,
    )
}

fn parse_duration_with_units(
    text: &str,
    steps_per_bar: u64,
    steps_per_beat: u64,
    default_unit: DefaultUnit,
) -> Result<u64> {
    let trimmed = text.trim().to_ascii_lowercase();
    ensure!(
        !trimmed.is_empty(),
        "Duration cannot be empty; use N steps, beats, or bars"
    );
    let (number, unit) = match trimmed.split_once(char::is_whitespace) {
        Some((n, u)) => (n, u.trim()),
        None => match trimmed.find(|c: char| !c.is_ascii_digit()) {
            Some(at) if at > 0 => (&trimmed[..at], &trimmed[at..]),
            _ => (trimmed.as_str(), ""),
        },
    };
    let count: u64 = number
        .parse()
        .with_context(|| format!("{text} is not a duration; use N steps, beats, or bars"))?;
    let per = match unit {
        "" => match default_unit {
            DefaultUnit::Bars => steps_per_bar,
            DefaultUnit::Steps => 1,
        },
        "s" | "step" | "steps" => 1,
        "beat" | "beats" => steps_per_beat,
        "b" | "bar" | "bars" => steps_per_bar,
        other => bail!("Unknown duration unit '{other}'; use steps, beats, or bars"),
    };
    count.checked_mul(per).context("Duration overflow")
}
