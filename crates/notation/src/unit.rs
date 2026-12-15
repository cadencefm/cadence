//! Units: how a number is written and how a typed text is read back.
//!
//! Each unit is one type with its full text, its short text for the inside of
//! a dial, and its reader together. A unit never checks a range; the
//! [`Spec`](crate::spec::Spec) that holds it does.

use crate::choice::{normalize_choice_token, ChoiceEnum};
use crate::note::{MidiNote, Spelling as NoteSpelling};
use crate::spec::{entry_index, Refusal, Sequence, Span};
use cadence_dsp::gain::MAX_CHANNEL_GAIN_CEILING_DB;
use cadence_dsp::level::LIN_FLOOR;
use cadence_dsp::level::{db_to_lin, lin_to_db};
use cadence_dsp::lofi::LOFI_BYPASS_BITS;
use std::fmt;
use std::marker::PhantomData;

/// How a parameter's number is written and read.
pub trait Unit: fmt::Debug {
    /// The value in full, as an inspector or a status line shows it.
    fn write(&self, value: f32, span: Span) -> String;

    /// The value as it fits inside a dial.
    fn write_short(&self, value: f32, span: Span) -> String {
        self.write(value, span)
    }

    /// The value a typed text stands for. `text` is trimmed and not empty.
    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal>;

    /// What may be typed, by example.
    fn hint(&self) -> &'static str;

    /// The value in the form it is kept in. A number unless the unit's values are
    /// names or a switch.
    fn keep(&self, value: f32) -> Kept<'static> {
        Kept::Number(value)
    }

    /// The value something kept stands for, when it is in the form this unit keeps.
    fn kept(&self, kept: Kept<'_>) -> Result<f32, Refusal> {
        match kept {
            Kept::Number(value) => Ok(value),
            Kept::Name(_) | Kept::Switch(_) => Err(Refusal::Unreadable),
        }
    }
}

/// A parameter's value as it is kept in a file or sent to another program: in a
/// form that means the same from one release to the next. A choice is kept by its
/// name and not by its place in a list, and nothing is kept as text made for a
/// person to read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kept<'a> {
    Number(f32),
    /// One of a closed set of choices, by its name.
    Name(&'a str),
    Switch(bool),
}

/// A typed number and whatever is written after it, lowercased:
/// `"-5 St"` is `(-5.0, "st")`.
fn quantity(text: &str) -> Result<(f32, String), Refusal> {
    let lower = text.trim().to_ascii_lowercase();
    let split = lower
        .char_indices()
        .rev()
        .take_while(|(_, c)| !(c.is_ascii_digit() || *c == '.'))
        .last()
        .map_or(lower.len(), |(at, _)| at);
    let (number, suffix) = lower.split_at(split);
    let value: f32 = number.trim().parse().map_err(|_| Refusal::Unreadable)?;
    if !value.is_finite() {
        return Err(Refusal::NotFinite);
    }
    Ok((value, suffix.trim().to_owned()))
}

/// A spelling accepted after a number, and what it does to the number.
enum Spelling {
    /// The number is the value.
    Same(&'static str),
    /// The number is this many times the value's unit.
    Times(&'static str, f32),
    /// The number is this many to one of the value's unit.
    Over(&'static str, f32),
}

/// Reads a number followed by one of `spellings`. Any other suffix names a
/// unit this value is not measured in.
fn measured(text: &str, spellings: &[Spelling]) -> Result<f32, Refusal> {
    let (value, suffix) = quantity(text)?;
    spellings
        .iter()
        .find_map(|spelling| match *spelling {
            Spelling::Same(s) if s == suffix => Some(value),
            Spelling::Times(s, factor) if s == suffix => Some(value * factor),
            Spelling::Over(s, divisor) if s == suffix => Some(value / divisor),
            _ => None,
        })
        .ok_or(Refusal::WrongUnit)
}

use Spelling::{Over, Same, Times};

/// The whole number nearest `value`, as text with its sign.
fn signed_whole(value: f32) -> String {
    format!("{:+}", value.round() as i32)
}

/// Decibels: `-6.0 dB`.
#[derive(Debug)]
pub struct Decibels;

impl Decibels {
    fn short(value: f32) -> String {
        if value.abs() < 0.05 {
            "0.0".into()
        } else if (value - value.round()).abs() < 0.05 {
            format!("{value:+.0}")
        } else {
            format!("{value:+.1}")
        }
    }
}

impl Unit for Decibels {
    fn write(&self, value: f32, _: Span) -> String {
        if value.abs() < 0.05 {
            "0.0 dB".into()
        } else {
            format!("{value:+.1} dB")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        Self::short(value)
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("db")])
    }

    fn hint(&self) -> &'static str {
        "dB (e.g. -6db, +3db, 0db)"
    }
}

/// A linear gain written in decibels, with `-inf` for silence. It is read in
/// decibels or as a percentage of unity gain.
#[derive(Debug)]
pub struct Gain;

impl Gain {
    fn is_silent(gain: f32) -> bool {
        !gain.is_finite() || f64::from(gain) <= LIN_FLOOR
    }

    /// The level without its unit: `-inf`, `+0.0`, `-6.0`.
    pub fn level(gain: f32) -> String {
        if Self::is_silent(gain) {
            return "-inf".into();
        }
        let text = format!("{:+.1}", lin_to_db(gain));
        if text == "-0.0" {
            "+0.0".into()
        } else {
            text
        }
    }

    /// [`Gain::level`] in six columns, so a moving readout does not shift.
    pub fn level_in_columns(gain: f32) -> String {
        format!("{:>6}", Self::level(gain))
    }
}

impl Unit for Gain {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{} dB", Self::level(value))
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if Self::is_silent(value) {
            "-inf".into()
        } else {
            Decibels::short(lin_to_db(value))
        }
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        let lower = text.to_ascii_lowercase();
        if let Some(percent) = lower.strip_suffix('%') {
            let (value, _) = quantity(percent)?;
            return Ok(value / 100.0);
        }
        let decibels = lower.strip_suffix("db").unwrap_or(&lower).trim();
        if decibels == "-inf" {
            return Ok(0.0);
        }
        let (value, suffix) = quantity(decibels)?;
        if !suffix.is_empty() {
            return Err(Refusal::WrongUnit);
        }
        if value > MAX_CHANNEL_GAIN_CEILING_DB {
            return Err(Refusal::OutOfRange(span));
        }
        Ok(if value == 0.0 { 1.0 } else { db_to_lin(value) })
    }

    fn hint(&self) -> &'static str {
        "dB or % of unity (e.g. 0, -3, -inf, 50%)"
    }
}

/// Hertz, rolling over to kilohertz: `440 Hz`, `1.43 kHz`.
#[derive(Debug)]
pub struct Hertz;

impl Unit for Hertz {
    fn write(&self, value: f32, _: Span) -> String {
        let size = value.abs();
        if size >= 999.5 {
            format!("{:.2} kHz", value / 1_000.0)
        } else if size < 9.995 {
            format!("{value:.2} Hz")
        } else if size < 99.95 && (value - value.round()).abs() >= 0.05 {
            format!("{value:.1} Hz")
        } else {
            format!("{value:.0} Hz")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        let size = value.abs();
        if size >= 999.5 {
            let kilohertz = value / 1_000.0;
            if kilohertz.abs() >= 10.0 {
                format!("{kilohertz:.0}k")
            } else {
                format!("{kilohertz:.1}k")
            }
        } else if size >= 10.0 {
            format!("{value:.0}")
        } else if size >= 1.0 {
            format!("{value:.1}")
        } else if size >= 0.005 {
            format!("{value:.2}")
        } else {
            "0".into()
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("hz"), Times("khz", 1_000.0)])
    }

    fn hint(&self) -> &'static str {
        "Hz or kHz (e.g. 1200hz, 1.8khz)"
    }
}

/// Seconds as they fit inside a dial: `2.5s`, `12s`.
fn short_seconds(value: f32) -> String {
    if value >= 10.0 {
        format!("{value:.0}s")
    } else {
        format!("{value:.1}s")
    }
}

/// Milliseconds, rolling over to seconds: `25.0 ms`, `1.50 s`.
#[derive(Debug)]
pub struct Milliseconds;

impl Unit for Milliseconds {
    fn write(&self, value: f32, _: Span) -> String {
        if value >= 1_000.0 {
            format!("{:.2} s", value / 1_000.0)
        } else {
            format!("{value:.1} ms")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if value >= 1_000.0 {
            short_seconds(value / 1_000.0)
        } else if value >= 10.0 {
            format!("{value:.0}ms")
        } else {
            format!("{value:.1}ms")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("ms"), Times("s", 1_000.0)])
    }

    fn hint(&self) -> &'static str {
        "ms or s (e.g. 25ms, 0.4s)"
    }
}

/// Seconds: `2.50 s`.
#[derive(Debug)]
pub struct Seconds;

impl Unit for Seconds {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{value:.2} s")
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        short_seconds(value)
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("s"), Over("ms", 1_000.0)])
    }

    fn hint(&self) -> &'static str {
        "s or ms (e.g. 2.5s, 400ms)"
    }
}

/// A ratio written as a percentage: `0.5` is `50%`.
///
/// A typed number without a percent sign is ambiguous. A whole number is a
/// percentage. A decimal is the ratio itself when the dial reaches that far,
/// and a percentage otherwise, so `0.4` and `40` both mean 40% and `1.0`
/// means 100%.
#[derive(Debug)]
pub struct Percent {
    /// Whether the value is written with its sign.
    pub signed: bool,
    /// Words that stand for zero.
    pub zero_words: &'static [&'static str],
    /// What may be typed, by example.
    pub hint: &'static str,
}

impl Percent {
    /// A share from nothing upward.
    pub const PLAIN: Self = Self {
        signed: false,
        zero_words: &[],
        hint: "a ratio or % (e.g. 0.5, 50%)",
    };

    /// An amount to either side of zero.
    pub const BIPOLAR: Self = Self {
        signed: true,
        zero_words: &["center", "sym", "off"],
        hint: "a ratio or % to either side (e.g. +25%, -0.5, center)",
    };
}

impl Unit for Percent {
    fn write(&self, value: f32, _: Span) -> String {
        if !self.signed {
            format!("{:.0}%", value * 100.0)
        } else if value.abs() < 0.005 {
            "0%".into()
        } else {
            format!("{:+.0}%", value * 100.0)
        }
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        let lower = text.to_ascii_lowercase();
        if self.zero_words.contains(&lower.as_str()) {
            return Ok(0.0);
        }
        let percent = lower.strip_suffix('%');
        let number = percent.unwrap_or(&lower).trim();
        let (value, suffix) = quantity(number)?;
        if !suffix.is_empty() {
            return Err(Refusal::WrongUnit);
        }
        let is_ratio =
            percent.is_none() && number.contains('.') && value.abs() <= span.reach().max(1.0);
        Ok(if is_ratio { value } else { value / 100.0 })
    }

    fn hint(&self) -> &'static str {
        self.hint
    }
}

/// Stereo position: `L50`, `Center`, `R20`.
#[derive(Debug)]
pub struct Pan;

impl Pan {
    fn side(value: f32) -> String {
        if value < 0.0 {
            format!("L{:.0}", -value * 100.0)
        } else {
            format!("R{:.0}", value * 100.0)
        }
    }

    /// The size of a typed `L` or `R` amount, from 0 to 100.
    fn amount(text: &str, span: Span) -> Result<f32, Refusal> {
        let text = text.trim();
        let (value, suffix) = quantity(text.strip_suffix('%').unwrap_or(text))?;
        if !suffix.is_empty() {
            return Err(Refusal::Unreadable);
        }
        if !(0.0..=100.0).contains(&value) {
            return Err(Refusal::OutOfRange(span));
        }
        Ok(value / 100.0)
    }
}

impl Unit for Pan {
    fn write(&self, value: f32, _: Span) -> String {
        if value.abs() < 0.02 {
            "Center".into()
        } else {
            Self::side(value)
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if value.abs() < 0.02 {
            "C".into()
        } else {
            Self::side(value)
        }
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        let lower = text.to_ascii_lowercase();
        if matches!(lower.as_str(), "c" | "center") {
            Ok(0.0)
        } else if let Some(left) = lower.strip_prefix('l') {
            Ok(-Self::amount(left, span)?)
        } else if let Some(right) = lower.strip_prefix('r') {
            Self::amount(right, span)
        } else {
            measured(&lower, &[Same(""), Over("%", 100.0)]).map_err(|_| Refusal::Unreadable)
        }
    }

    fn hint(&self) -> &'static str {
        "L50 / C / R50, a ratio or % (e.g. -0.5, 20%)"
    }
}

/// Semitones: `+7 st`, or `+7.0 st` where fractions of a semitone count.
#[derive(Debug)]
pub struct Semitones {
    /// Whether tenths of a semitone are written.
    pub fractional: bool,
}

impl Semitones {
    pub const WHOLE: Self = Self { fractional: false };
    pub const FRACTIONAL: Self = Self { fractional: true };
}

impl Unit for Semitones {
    fn write(&self, value: f32, _: Span) -> String {
        if self.fractional {
            format!("{value:+.1} st")
        } else {
            format!("{} st", signed_whole(value))
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        let value = if self.fractional {
            value
        } else {
            value.round()
        };
        if value.abs() < 0.05 {
            "0st".into()
        } else if (value - value.round()).abs() < 0.05 {
            format!("{value:+.0}st")
        } else {
            format!("{value:+.1}")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(
            text,
            &[Same(""), Same("st"), Same("semi"), Same("semitones")],
        )
    }

    fn hint(&self) -> &'static str {
        "semitones (e.g. -12, +7st)"
    }
}

/// Cents: `+7 ct`.
#[derive(Debug)]
pub struct Cents;

impl Unit for Cents {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{value:+.0} ct")
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        format!("{value:+.0}c")
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("ct"), Same("cents")])
    }

    fn hint(&self) -> &'static str {
        "cents (e.g. -12, +7ct)"
    }
}

/// An angle in degrees: `90°`.
#[derive(Debug)]
pub struct Angle;

impl Unit for Angle {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{value:.0}°")
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("°"), Same("deg")])
    }

    fn hint(&self) -> &'static str {
        "degrees (e.g. 90, 180°)"
    }
}

/// Octaves: `+2.00 oct`.
#[derive(Debug)]
pub struct Octaves {
    /// Whether zero is written `Off` and read from `off`.
    pub off_at_zero: bool,
}

impl Octaves {
    pub const PLAIN: Self = Self { off_at_zero: false };
    pub const OR_OFF: Self = Self { off_at_zero: true };

    fn is_off(&self, value: f32) -> bool {
        self.off_at_zero && value.abs() < 0.02
    }
}

impl Unit for Octaves {
    fn write(&self, value: f32, _: Span) -> String {
        if self.is_off(value) {
            "Off".into()
        } else {
            format!("{value:+.2} oct")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if self.is_off(value) {
            "Off".into()
        } else if value.abs() < 0.05 {
            "0.0".into()
        } else {
            format!("{value:+.1}")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        if self.off_at_zero && matches!(text.to_ascii_lowercase().as_str(), "off" | "none") {
            return Ok(0.0);
        }
        measured(text, &[Same(""), Same("oct"), Same("octaves")])
    }

    fn hint(&self) -> &'static str {
        if self.off_at_zero {
            "octaves (e.g. +2.5, -1.5, off)"
        } else {
            "octaves (e.g. +2.0, -0.5oct)"
        }
    }
}

/// A MIDI note number written by its name: `C3 (48)`.
#[derive(Debug)]
pub struct Note;

impl Note {
    fn note(value: f32, span: Span) -> MidiNote {
        MidiNote::nearest(span.clamp(value.round()) as i32)
    }
}

impl Unit for Note {
    fn write(&self, value: f32, span: Span) -> String {
        let note = Self::note(value, span);
        format!("{} ({})", note.name(NoteSpelling::Common), note.get())
    }

    fn write_short(&self, value: f32, span: Span) -> String {
        Self::note(value, span)
            .name(NoteSpelling::Common)
            .to_owned()
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        if let Ok(number) = text.parse::<u8>() {
            return Ok(f32::from(number));
        }
        MidiNote::parse_in_octave(text, 4)
            .map(|note| f32::from(note.get()))
            .ok_or(Refusal::Unreadable)
    }

    fn hint(&self) -> &'static str {
        "MIDI number or note name (e.g. 60, C3, F#4)"
    }
}

/// Sixteenth-note steps: `0.75 steps`. A note fraction is read as steps, so
/// `1/8` is two.
#[derive(Debug)]
pub struct Steps;

impl Unit for Steps {
    fn write(&self, value: f32, _: Span) -> String {
        if value >= 10.0 {
            format!("{value:.1} steps")
        } else {
            format!("{value:.2} steps")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if value.abs() < 10.0 {
            format!("{value:.1}st")
        } else if (value - value.round()).abs() < 0.05 {
            format!("{value:.0}st")
        } else {
            format!("{value:.1}")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        if let Some((numerator, denominator)) = text.split_once('/') {
            let numerator: u32 = numerator.trim().parse().map_err(|_| Refusal::Unreadable)?;
            let denominator: u32 = denominator
                .trim()
                .parse()
                .map_err(|_| Refusal::Unreadable)?;
            if denominator == 0 {
                return Err(Refusal::Unreadable);
            }
            // A fraction is a note value, and a whole note holds sixteen steps.
            return Ok(numerator as f32 * 16.0 / denominator as f32);
        }
        measured(text, &[Same(""), Same("steps"), Same("step"), Same("stp")])
    }

    fn hint(&self) -> &'static str {
        "16th-note steps or a note fraction (e.g. 3, 1.5, 3/16, 1/8)"
    }
}

/// A whole count of steps to either side: `+4`.
#[derive(Debug)]
pub struct Shift;

impl Unit for Shift {
    fn write(&self, value: f32, _: Span) -> String {
        signed_whole(value)
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("steps"), Same("step")])
    }

    fn hint(&self) -> &'static str {
        "steps (e.g. +1, -4)"
    }
}

/// Scale degrees to either side: `+2 deg`.
#[derive(Debug)]
pub struct ScaleDegrees;

impl Unit for ScaleDegrees {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{} deg", signed_whole(value))
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        format!("{}d", signed_whole(value))
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(
            text,
            &[Same(""), Same("deg"), Same("degree"), Same("degrees")],
        )
    }

    fn hint(&self) -> &'static str {
        "scale degrees (e.g. -7, +2)"
    }
}

/// A whole multiple: `×4`.
#[derive(Debug)]
pub struct Multiplier;

impl Unit for Multiplier {
    fn write(&self, value: f32, span: Span) -> String {
        format!("×{}", span.clamp(value.round()) as u8)
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text.trim_start_matches(['×', 'x', 'X']), &[Same("")])
    }

    fn hint(&self) -> &'static str {
        "a whole multiple (e.g. 2, ×4)"
    }
}

/// Tempo in beats per minute: `128 BPM`, `124.5 BPM`.
#[derive(Debug)]
pub struct Tempo;

impl Tempo {
    fn number(value: f32) -> String {
        if (value - value.round()).abs() < 0.05 {
            format!("{:.0}", value.round())
        } else {
            format!("{value:.1}")
        }
    }
}

impl Unit for Tempo {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{} BPM", Self::number(value))
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        Self::number(value)
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("bpm")])
    }

    fn hint(&self) -> &'static str {
        "BPM (e.g. 128, 124.5bpm)"
    }
}

/// Bit depth: `12.0 bit`. At full depth nothing is reduced, and it reads `Off`.
#[derive(Debug)]
pub struct Bits;

impl Unit for Bits {
    fn write(&self, value: f32, _: Span) -> String {
        if value >= LOFI_BYPASS_BITS {
            "24 bit (Off)".into()
        } else {
            format!("{value:.1} bit")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if value >= LOFI_BYPASS_BITS {
            "Off".into()
        } else if (value - value.round()).abs() < 0.05 {
            format!("{value:.0}b")
        } else {
            format!("{value:.1}b")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("bit"), Same("bits")])
    }

    fn hint(&self) -> &'static str {
        "bits (e.g. 8, 12 bit)"
    }
}

/// A compression ratio: `4.0:1`.
#[derive(Debug)]
pub struct Ratio;

impl Unit for Ratio {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{value:.1}:1")
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if (value - value.round()).abs() < 0.05 {
            format!("{value:.0}:1")
        } else {
            format!("{value:.1}:1")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text.strip_suffix(":1").unwrap_or(text), &[Same("")])
    }

    fn hint(&self) -> &'static str {
        "ratio (e.g. 4, 8:1)"
    }
}

/// A filter's Q: `0.71`.
#[derive(Debug)]
pub struct Quality;

impl Unit for Quality {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{value:.2}")
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        let lower = text.to_ascii_lowercase();
        measured(
            lower.strip_prefix('q').unwrap_or(&lower),
            &[Same(""), Same("q")],
        )
    }

    fn hint(&self) -> &'static str {
        "Q (e.g. 0.7, 2.5, 6.0)"
    }
}

/// A bare number with a fixed count of decimals.
#[derive(Debug)]
pub struct Plain {
    pub decimals: usize,
    pub signed: bool,
}

impl Plain {
    /// A count: `12`.
    pub const COUNT: Self = Self {
        decimals: 0,
        signed: false,
    };

    /// An amount to either side of zero, to two decimals: `+0.50`.
    pub const SIGNED: Self = Self {
        decimals: 2,
        signed: true,
    };
}

impl Unit for Plain {
    fn write(&self, value: f32, _: Span) -> String {
        let decimals = self.decimals;
        if self.signed {
            format!("{value:+.decimals$}")
        } else {
            format!("{value:.decimals$}")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same("")])
    }

    fn hint(&self) -> &'static str {
        "a number (e.g. 2, 0.5)"
    }
}

/// A position in a sample, in frames, with its share of the sample:
/// `12000 (25%)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    /// How many frames the sample holds.
    pub length: usize,
    /// Whether the position at the very end of the sample is called `End`.
    pub names_end: bool,
}

impl Frames {
    fn frame(value: f32) -> usize {
        value.round().max(0.0) as usize
    }

    fn is_end(&self, frame: usize) -> bool {
        self.names_end && frame == self.length
    }
}

impl Unit for Frames {
    fn write(&self, value: f32, _: Span) -> String {
        let frame = Self::frame(value);
        if self.is_end(frame) {
            "End".into()
        } else if self.length > 0 {
            let share = frame.min(self.length) as f32 / self.length as f32 * 100.0;
            format!("{frame} ({share:.0}%)")
        } else {
            format!("{frame}")
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        let frame = Self::frame(value);
        if self.is_end(frame) {
            "End".into()
        } else if frame >= 100_000 {
            format!("{:.0}k", frame as f64 / 1_000.0)
        } else if frame >= 10_000 {
            format!("{:.1}k", frame as f64 / 1_000.0)
        } else {
            format!("{frame}")
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        if self.names_end && matches!(text.to_ascii_lowercase().as_str(), "end" | "full") {
            return Ok(self.length as f32);
        }
        text.parse::<usize>()
            .map(|frame| frame as f32)
            .map_err(|_| Refusal::Unreadable)
    }

    fn hint(&self) -> &'static str {
        if self.names_end {
            "a frame number, or end"
        } else {
            "a frame number"
        }
    }
}

/// Off or on.
#[derive(Debug)]
pub struct Toggle;

impl Unit for Toggle {
    fn write(&self, value: f32, _: Span) -> String {
        if value >= 0.5 { "On" } else { "Off" }.into()
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        match normalize_choice_token(text).as_str() {
            "on" | "true" | "1" | "yes" | "one_shot" | "oneshot" => Ok(1.0),
            "off" | "false" | "0" | "no" | "gate" => Ok(0.0),
            _ => Err(Refusal::Unreadable),
        }
    }

    fn hint(&self) -> &'static str {
        "on or off"
    }

    fn keep(&self, value: f32) -> Kept<'static> {
        Kept::Switch(value >= 0.5)
    }

    fn kept(&self, kept: Kept<'_>) -> Result<f32, Refusal> {
        match kept {
            Kept::Switch(on) => Ok(f32::from(u8::from(on))),
            Kept::Number(_) | Kept::Name(_) => Err(Refusal::Unreadable),
        }
    }
}

/// One of a closed set of named choices, held as its index.
pub struct Choice<T>(PhantomData<fn() -> T>);

impl<T> Choice<T> {
    pub const UNIT: Self = Self(PhantomData);
}

impl<T> fmt::Debug for Choice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Choice<{}>", std::any::type_name::<T>())
    }
}

impl<T: ChoiceEnum> Unit for Choice<T> {
    fn write(&self, value: f32, _: Span) -> String {
        T::from_index(value.round().max(0.0) as usize)
            .label()
            .into()
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        T::parse(text)
            .map(|choice| choice.to_index() as f32)
            .ok_or(Refusal::Unreadable)
    }

    fn hint(&self) -> &'static str {
        "a name or its index"
    }

    fn keep(&self, value: f32) -> Kept<'static> {
        Kept::Name(T::from_index(value.round().max(0.0) as usize).slug())
    }

    fn kept(&self, kept: Kept<'_>) -> Result<f32, Refusal> {
        let Kept::Name(name) = kept else {
            return Err(Refusal::Unreadable);
        };
        let choice = T::kept_as(name).ok_or(Refusal::NotListed)?;
        Ok(choice.to_index() as f32)
    }
}

/// A short list of supported values, each written by a label.
#[derive(Debug)]
pub struct Listed {
    values: &'static [f32],
    labels: &'static [&'static str],
}

impl Listed {
    /// `values` in rising order with one label each. At least two.
    pub const fn new(values: &'static [f32], labels: &'static [&'static str]) -> Self {
        assert!(values.len() == labels.len() && values.len() >= 2);
        Self { values, labels }
    }

    pub const fn values(&self) -> &'static [f32] {
        self.values
    }
}

impl Unit for Listed {
    fn write(&self, value: f32, _: Span) -> String {
        self.labels[entry_index(self.values, value)].into()
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        self.labels
            .iter()
            .position(|label| *label == text)
            .map(|at| self.values[at])
            .ok_or(Refusal::Unreadable)
    }

    fn hint(&self) -> &'static str {
        "one of its listed values, as written"
    }
}

impl Sequence for Listed {
    fn step(&self, from: f32, by: i32) -> f32 {
        let last = self.values.len() as i32 - 1;
        let at = entry_index(self.values, from) as i32;
        self.values[(at + by).clamp(0, last) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: Span = Span::new(0.0, 1.0);
    const WIDE: Span = Span::new(0.0, 2.0);
    const EITHER: Span = Span::new(-1.0, 1.0);

    #[test]
    fn a_number_is_split_from_what_follows_it() {
        assert_eq!(quantity("-5 St"), Ok((-5.0, "st".into())));
        assert_eq!(quantity("1.8kHz"), Ok((1.8, "khz".into())));
        assert_eq!(quantity("1e3"), Ok((1000.0, String::new())));
        assert_eq!(quantity("90°"), Ok((90.0, "°".into())));
        assert_eq!(quantity("abc"), Err(Refusal::Unreadable));
        assert_eq!(quantity("inf"), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_suffix_of_another_unit_is_named_as_such() {
        assert_eq!(Decibels.read("7ct", UNIT), Err(Refusal::WrongUnit));
        assert_eq!(Hertz.read("25ms", UNIT), Err(Refusal::WrongUnit));
        assert_eq!(Hertz.read("1.8khz", UNIT), Ok(1800.0));
        assert_eq!(Milliseconds.read("0.4s", UNIT), Ok(400.0));
        assert_eq!(Seconds.read("400ms", UNIT), Ok(0.4));
    }

    #[test]
    fn hertz_keeps_three_figures() {
        let cases = [
            (0.35, "0.35 Hz"),
            (2.6667, "2.67 Hz"),
            (12.5, "12.5 Hz"),
            (20.0, "20 Hz"),
            (840.0, "840 Hz"),
            (1_430.0, "1.43 kHz"),
        ];
        for (value, text) in cases {
            assert_eq!(Hertz.write(value, UNIT), text);
        }
    }

    #[test]
    fn a_bare_number_on_a_percent_dial() {
        let percent = Percent::PLAIN;
        assert_eq!(percent.read("40", UNIT), Ok(0.4));
        assert_eq!(percent.read("40%", UNIT), Ok(0.4));
        assert_eq!(percent.read("0.4", UNIT), Ok(0.4));
        assert_eq!(percent.read("1", UNIT), Ok(0.01));
        assert_eq!(percent.read("1.0", UNIT), Ok(1.0));
        // Past the dial's reach a decimal can only be a percentage.
        assert_eq!(percent.read("1.5", UNIT), Ok(0.015));
        assert_eq!(percent.read("1.5", WIDE), Ok(1.5));
        assert_eq!(percent.read("150", WIDE), Ok(1.5));
    }

    #[test]
    fn a_bipolar_percent_shows_its_sign_and_reads_its_centre() {
        let percent = Percent::BIPOLAR;
        assert_eq!(percent.write(0.0, EITHER), "0%");
        assert_eq!(percent.write(-0.001, EITHER), "0%");
        assert_eq!(percent.write(0.5, EITHER), "+50%");
        assert_eq!(percent.write(-0.25, EITHER), "-25%");
        assert_eq!(percent.read("center", EITHER), Ok(0.0));
        assert_eq!(percent.read("-0.5", EITHER), Ok(-0.5));
        assert_eq!(
            Percent::PLAIN.read("center", UNIT),
            Err(Refusal::Unreadable)
        );
    }

    #[test]
    fn pan_reads_sides_centre_percent_and_decimals() {
        for text in ["C", "center", "CENTER", "L0", "R0%", "0", "-0.0"] {
            assert_eq!(Pan.read(text, EITHER), Ok(0.0), "{text}");
        }
        assert_eq!(Pan.read("L50", EITHER), Ok(-0.5));
        assert_eq!(Pan.read("r 20%", EITHER), Ok(0.2));
        assert_eq!(Pan.read("-25%", EITHER), Ok(-0.25));
        assert_eq!(Pan.read("L150", EITHER), Err(Refusal::OutOfRange(EITHER)));
        assert_eq!(Pan.write(-0.5, EITHER), "L50");
        assert_eq!(Pan.write(0.0, EITHER), "Center");
        assert_eq!(Pan.write_short(0.0, EITHER), "C");
    }

    #[test]
    fn gain_reads_decibels_silence_and_percent() {
        let span = Span::new(0.0, 2.0);
        for text in ["-inf", "-infdb", "-INF dB"] {
            assert_eq!(Gain.read(text, span), Ok(0.0), "{text}");
        }
        for text in ["0", "0.0", "+0", "-0.0", "0dB", "+0.0 dB", "-0.0 dB"] {
            assert_eq!(Gain.read(text, span), Ok(1.0), "{text}");
        }
        assert_eq!(Gain.read("-6", span), Ok(db_to_lin(-6.0)));
        assert_eq!(Gain.read("50%", span), Ok(0.5));
        assert_eq!(Gain.read("+40", span), Err(Refusal::OutOfRange(span)));
        assert_eq!(Gain.write_short(0.0, span), "-inf");
    }

    #[test]
    fn a_level_never_reads_minus_zero_and_silence_reads_minus_infinity() {
        for silent in [0.0, LIN_FLOOR as f32, -1.0, f32::NAN] {
            assert_eq!(Gain::level(silent), "-inf");
        }
        assert_eq!(Gain::level(1.0), "+0.0");
        assert_eq!(Gain::level(db_to_lin(-0.02)), "+0.0");
        assert_eq!(Gain::level(db_to_lin(-6.0)), "-6.0");
        assert_eq!(Gain::level(db_to_lin(6.0)), "+6.0");
        assert_eq!(Gain::level_in_columns(0.0), "  -inf");
        assert_eq!(Gain::level_in_columns(db_to_lin(-18.4)), " -18.4");
        let span = Span::new(0.0, 2.0);
        assert_eq!(Gain.write(0.0, span), "-inf dB");
        assert_eq!(Gain.write(1.0, span), "+0.0 dB");
        assert_eq!(Gain.write(db_to_lin(3.5), span), "+3.5 dB");
    }

    #[test]
    fn a_note_is_read_by_number_or_name() {
        let span = Span::new(0.0, 127.0);
        assert_eq!(Note.read("60", span), Ok(60.0));
        assert_eq!(Note.read("C4", span), Ok(60.0));
        assert_eq!(Note.read("F#3", span), Ok(54.0));
        assert_eq!(Note.read("Bb2", span), Ok(46.0));
        assert_eq!(Note.read("H4", span), Err(Refusal::Unreadable));
        assert_eq!(Note.write(60.0, span), "C4 (60)");
        assert_eq!(Note.write_short(60.0, span), "C4");
    }

    #[test]
    fn steps_read_note_fractions() {
        assert_eq!(Steps.read("3/16", WIDE), Ok(3.0));
        assert_eq!(Steps.read("1/8", WIDE), Ok(2.0));
        assert_eq!(Steps.read("0.75 steps", WIDE), Ok(0.75));
        assert_eq!(Steps.read("1/0", WIDE), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_toggle_reads_the_words_for_each_state() {
        for text in ["on", "TRUE", "1", "yes", "one shot"] {
            assert_eq!(Toggle.read(text, UNIT), Ok(1.0), "{text}");
        }
        for text in ["off", "false", "0", "no", "gate"] {
            assert_eq!(Toggle.read(text, UNIT), Ok(0.0), "{text}");
        }
        assert_eq!(Toggle.write(1.0, UNIT), "On");
        assert_eq!(Toggle.write(0.49, UNIT), "Off");
    }

    #[test]
    fn frames_name_the_end_and_their_share_of_the_sample() {
        let sample = Span::new(0.0, 48_000.0);
        let start = Frames {
            length: 48_000,
            names_end: false,
        };
        let end = Frames {
            length: 48_000,
            names_end: true,
        };
        assert_eq!(start.write(12_000.0, sample), "12000 (25%)");
        assert_eq!(start.write(0.0, sample), "0 (0%)");
        assert_eq!(start.write(48_000.0, sample), "48000 (100%)");
        assert_eq!(end.write(48_000.0, sample), "End");
        assert_eq!(end.write_short(48_000.0, sample), "End");
        assert_eq!(end.write_short(24_000.0, sample), "24.0k");
        assert_eq!(end.read("end", sample), Ok(48_000.0));
        assert_eq!(start.read("end", sample), Err(Refusal::Unreadable));
    }
}
