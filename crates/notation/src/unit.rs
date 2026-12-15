//! Units: how a number is written and how a typed text is read back.
//!
//! Each unit is one type with its full text, its short text for the inside of
//! a dial, and its reader together. Whatever a unit writes, in full or short,
//! it reads back as a value it writes the same way. A unit never checks a
//! range; the [`Spec`](crate::spec::Spec) that holds it does.
//!
//! A number that rounds to zero is written without a sign.
//!
//! A share, such as a percentage, a stereo position or a gain typed with `%`, is
//! read by one rule. A number with `%` after it is a percentage. A bare number
//! written in digits alone is a percentage too; one written with a decimal point
//! or an exponent is the share itself when the dial reaches that far, and a
//! percentage otherwise. So `40`, `40%` and `0.4` are all 40%, and `1.0` is all
//! of it.

use crate::choice::{normalize_choice_token, ChoiceEnum};
use crate::note::{MidiNote, Spelling as NoteSpelling};
use crate::spec::{entry_index, Refusal, Sequence, Span};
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

/// Below this every whole number is an `f32`, and above it every `f32` is whole.
const EVERY_WHOLE: f32 = (1_u32 << f32::MANTISSA_DIGITS) as f32;

/// The size of `value` to so many decimals. It is counted in cells of its last decimal
/// in `f32`, and a half cell is rounded away from zero, as a step of a power of ten
/// cells to one ([`Step::quanta`](crate::spec::Step::quanta)) counts and rounds it, so
/// a value off such a step's grid is written on the side the step takes it to.
fn rounded(value: f32, decimals: usize) -> f64 {
    let shift = 10_f32.powi(decimals as i32);
    let cells = value.abs() * shift;
    // So many cells that none is a half is the number it is.
    if cells < EVERY_WHOLE {
        f64::from(cells.round()) / f64::from(shift)
    } else {
        f64::from(value.abs())
    }
}

/// A number to so many decimals, of the size [`rounded`] gives. One that rounds to zero
/// has no sign; any other has its minus sign, and its plus sign too when `signed`.
fn number(value: f32, decimals: usize, signed: bool) -> String {
    if value.is_nan() {
        return format!("{value}");
    }
    let size = format!("{:.decimals$}", rounded(value, decimals));
    if size.bytes().all(|byte| matches!(byte, b'0' | b'.')) {
        size
    } else if value < 0.0 {
        format!("-{size}")
    } else if signed {
        format!("+{size}")
    } else {
        size
    }
}

/// The whole number nearest `value`, as text with its sign.
fn signed_whole(value: f32) -> String {
    number(value, 0, true)
}

/// A number to a tenth, and bare when its tenth is nought: `2.5`, `3`. Whether it is
/// whole is read from the tenth it is written to, so the two never disagree.
fn tenths(value: f32, signed: bool) -> String {
    let text = number(value, 1, signed);
    match text.strip_suffix(".0") {
        Some(whole) => whole.to_owned(),
        None => text,
    }
}

/// A share typed for a dial, by the rule the module states.
fn share(text: &str, span: Span) -> Result<f32, Refusal> {
    let percent = text.strip_suffix('%');
    let typed = percent.unwrap_or(text).trim();
    let (value, suffix) = quantity(typed)?;
    if !suffix.is_empty() {
        return Err(Refusal::WrongUnit);
    }
    let digits = typed.trim_start_matches(['+', '-']);
    let whole = digits.bytes().all(|byte| byte.is_ascii_digit());
    let is_share = percent.is_none() && !whole && value.abs() <= span.reach().max(1.0);
    Ok(if is_share { value } else { value / 100.0 })
}

/// Reads a written form with a note in brackets after the value, such as
/// `C4 (60)`: the value before the brackets, when the unit writes it so. Text
/// without brackets is read as `value` reads it.
fn bracketed(
    unit: &dyn Unit,
    text: &str,
    span: Span,
    value: impl Fn(&str) -> Result<f32, Refusal>,
) -> Result<f32, Refusal> {
    match text.split_once(" (") {
        Some((head, _)) if text.ends_with(')') => {
            let read = value(head.trim())?;
            let written = unit.write(read, span);
            if written.eq_ignore_ascii_case(text) {
                Ok(read)
            } else {
                Err(Refusal::Unreadable)
            }
        }
        _ => value(text),
    }
}

/// Decibels: `-6.0 dB`.
#[derive(Debug)]
pub struct Decibels;

impl Decibels {
    /// To a tenth, bare when whole, and `0.0` at nought: `-6`, `+3.5`, `0.0`.
    fn short(value: f32) -> String {
        match tenths(value, true) {
            zero if zero == "0" => "0.0".into(),
            text => text,
        }
    }
}

impl Unit for Decibels {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{} dB", number(value, 1, true))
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

    /// The level without its unit: `-inf`, `0.0`, `-6.0`, `+3.5`.
    pub fn level(gain: f32) -> String {
        if Self::is_silent(gain) {
            return "-inf".into();
        }
        number(lin_to_db(gain), 1, true)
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
        if lower.ends_with('%') {
            return share(&lower, span);
        }
        let decibels = lower.strip_suffix("db").unwrap_or(&lower).trim();
        if decibels == "-inf" {
            return Ok(0.0);
        }
        let (value, suffix) = quantity(decibels)?;
        if !suffix.is_empty() {
            return Err(Refusal::WrongUnit);
        }
        Ok(db_to_lin(value))
    }

    fn hint(&self) -> &'static str {
        "dB or % of unity (e.g. 0, -3, -inf, 50%)"
    }
}

/// Hertz: kilohertz to the hundredth from a thousand (`1.43 kHz`, `12.50 kHz`), whole
/// hertz from a hundred (`440 Hz`), a tenth from ten, bare when it is nought (`12.5 Hz`,
/// `20 Hz`), a hundredth from one (`2.67 Hz`), a thousandth from a tenth (`0.350 Hz`)
/// and a ten-thousandth below that (`0.0125 Hz`, `0.0050 Hz`). Inside a dial, whole
/// from ten (`440`), a tenth from one (`2.7`), a hundredth from a tenth (`0.35`) and a
/// thousandth below that (`0.013`), and kilohertz alike from a thousand (`1.4k`, `12k`).
/// A value is written in the band its figure falls in once it is rounded, so what is
/// written reads back as a value written the same way.
#[derive(Debug)]
pub struct Hertz;

impl Unit for Hertz {
    fn write(&self, value: f32, _: Span) -> String {
        if rounded(value, 0) >= 1_000.0 {
            format!("{} kHz", number(value / 1_000.0, 2, false))
        } else if rounded(value, 1) >= 100.0 {
            format!("{} Hz", number(value, 0, false))
        } else if rounded(value, 2) >= 10.0 {
            format!("{} Hz", tenths(value, false))
        } else if rounded(value, 3) >= 1.0 {
            format!("{} Hz", number(value, 2, false))
        } else if rounded(value, 4) >= 0.1 {
            format!("{} Hz", number(value, 3, false))
        } else {
            format!("{} Hz", number(value, 4, false))
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        let text = if rounded(value, 0) >= 1_000.0 {
            let kilohertz = value / 1_000.0;
            if rounded(kilohertz, 1) >= 10.0 {
                format!("{}k", number(kilohertz, 0, false))
            } else {
                format!("{}k", number(kilohertz, 1, false))
            }
        } else if rounded(value, 1) >= 10.0 {
            number(value, 0, false)
        } else if rounded(value, 2) >= 1.0 {
            number(value, 1, false)
        } else if rounded(value, 3) >= 0.1 {
            number(value, 2, false)
        } else {
            number(value, 3, false)
        };
        if text.bytes().all(|byte| matches!(byte, b'0' | b'.')) {
            "0".into()
        } else {
            text
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(
            text,
            &[
                Same(""),
                Same("hz"),
                Times("khz", 1_000.0),
                Times("k", 1_000.0),
            ],
        )
    }

    fn hint(&self) -> &'static str {
        "Hz or kHz (e.g. 1200hz, 1.8khz)"
    }
}

/// Seconds as they fit inside a dial, to three figures: `2.50s`, `12.5s`, `120s`.
fn short_seconds(value: f32) -> String {
    if rounded(value, 1) >= 100.0 {
        format!("{}s", number(value, 0, false))
    } else if rounded(value, 2) >= 10.0 {
        format!("{}s", number(value, 1, false))
    } else {
        format!("{}s", number(value, 2, false))
    }
}

/// Milliseconds, to a hundredth below one and a tenth up to a second, rolling over to
/// seconds to the millisecond and from ten seconds to the hundredth: `0.12 ms`,
/// `25.0 ms`, `1.995 s`, `12.50 s`. Inside a dial: `0.12ms`, `2.5ms`, `25ms`,
/// `1.95s`. A value is written in the band its figure falls in once it is rounded, so
/// what is written reads back as a value written the same way.
#[derive(Debug)]
pub struct Milliseconds;

impl Unit for Milliseconds {
    fn write(&self, value: f32, _: Span) -> String {
        let seconds = value / 1_000.0;
        if rounded(seconds, 3) >= 10.0 {
            format!("{} s", number(seconds, 2, false))
        } else if rounded(value, 1) >= 1_000.0 {
            format!("{} s", number(seconds, 3, false))
        } else if rounded(value, 2) >= 1.0 {
            format!("{} ms", number(value, 1, false))
        } else {
            format!("{} ms", number(value, 2, false))
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if rounded(value, 0) >= 1_000.0 {
            short_seconds(value / 1_000.0)
        } else if rounded(value, 1) >= 10.0 {
            format!("{}ms", number(value, 0, false))
        } else if rounded(value, 2) >= 1.0 {
            format!("{}ms", number(value, 1, false))
        } else {
            format!("{}ms", number(value, 2, false))
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("ms"), Times("s", 1_000.0)])
    }

    fn hint(&self) -> &'static str {
        "ms or s (e.g. 25ms, 0.4s)"
    }
}

/// Seconds: `2.50 s`, and inside a dial `2.50s`, `12.5s`.
#[derive(Debug)]
pub struct Seconds;

impl Unit for Seconds {
    fn write(&self, value: f32, _: Span) -> String {
        format!("{} s", number(value, 2, false))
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

/// A ratio written as a percentage: `0.5` is `50%`. A typed number is read as a
/// share, by the one rule the [module](self) states.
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
        format!("{}%", number(value * 100.0, 0, self.signed))
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        let lower = text.to_ascii_lowercase();
        if self.zero_words.contains(&lower.as_str()) {
            return Ok(0.0);
        }
        share(&lower, span)
    }

    fn hint(&self) -> &'static str {
        self.hint
    }
}

/// Stereo position: `L50`, `Center`, `R20`. What follows `L` or `R`, and a
/// number typed alone, is read as a share.
#[derive(Debug)]
pub struct Pan;

impl Pan {
    fn side(value: f32) -> String {
        if value < 0.0 {
            format!("L{}", number(-value * 100.0, 0, false))
        } else {
            format!("R{}", number(value * 100.0, 0, false))
        }
    }

    /// How far a typed `L` or `R` goes to its side.
    fn amount(text: &str, span: Span) -> Result<f32, Refusal> {
        let amount = share(text.trim(), span)?;
        if amount < 0.0 {
            return Err(Refusal::Unreadable);
        }
        Ok(amount)
    }

    /// Whether a position is written as the centre: whether its share of a side is
    /// written as nought.
    fn is_centre(value: f32) -> bool {
        number(value * 100.0, 0, false) == "0"
    }
}

impl Unit for Pan {
    fn write(&self, value: f32, _: Span) -> String {
        if Self::is_centre(value) {
            "Center".into()
        } else {
            Self::side(value)
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if Self::is_centre(value) {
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
            share(&lower, span)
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
            format!("{} st", number(value, 1, true))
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
        let text = tenths(value, true);
        if text.contains('.') {
            text
        } else {
            format!("{text}st")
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
        format!("{} ct", signed_whole(value))
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        format!("{}c", signed_whole(value))
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("ct"), Same("c"), Same("cents")])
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
        format!("{}°", number(value, 0, false))
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        measured(text, &[Same(""), Same("°"), Same("deg")])
    }

    fn hint(&self) -> &'static str {
        "degrees (e.g. 90, 180°)"
    }
}

/// Octaves: `+2.00 oct`, and inside a dial to the tenth, `+2.0`. One that is off at zero
/// is written `Off` where it is written as nought, `0.00`, and read from `off` or
/// `none`. Inside a dial it is written `Off` only then, to the hundredth while it rounds
/// to less than a tenth of an octave at a hundredth (`+0.05`, `-0.09`), and to the tenth
/// from there (`+0.1`).
#[derive(Debug)]
pub struct Octaves {
    /// Whether zero is written `Off` and read from `off`.
    pub off_at_zero: bool,
}

impl Octaves {
    pub const PLAIN: Self = Self { off_at_zero: false };
    pub const OR_OFF: Self = Self { off_at_zero: true };

    /// Whether the value is written `Off`: whether it is written as nought.
    fn is_off(&self, value: f32) -> bool {
        self.off_at_zero && number(value, 2, true) == "0.00"
    }
}

impl Unit for Octaves {
    fn write(&self, value: f32, _: Span) -> String {
        if self.is_off(value) {
            "Off".into()
        } else {
            format!("{} oct", number(value, 2, true))
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if self.is_off(value) {
            return "Off".into();
        }
        let hundredths = self.off_at_zero && rounded(value, 2) < 0.1;
        number(value, if hundredths { 2 } else { 1 }, true)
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

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        bracketed(self, text, span, |text| {
            if let Ok(number) = text.parse::<u8>() {
                return Ok(f32::from(number));
            }
            MidiNote::parse_in_octave(text, 4)
                .map(|note| f32::from(note.get()))
                .ok_or(Refusal::Unreadable)
        })
    }

    fn hint(&self) -> &'static str {
        "MIDI number or note name (e.g. 60, C3, F#4)"
    }
}

/// Sixteenth-note steps, to two figures below one: `0.056 steps`, `0.75 steps`,
/// `3.00 steps`, `12.5 steps`, and inside a dial the bare number: `0.75`, `3.0`. A dial
/// shows its parameter's label below the value, and the unit only with the value in
/// full, when a person dwells on it. A note value is read as the steps it lasts, as
/// [`NoteValue`] reads one, so `1/8` is two. `st` is semitones, and is refused here
/// as another unit.
#[derive(Debug)]
pub struct Steps;

impl Unit for Steps {
    fn write(&self, value: f32, _: Span) -> String {
        if rounded(value, 2) >= 10.0 {
            format!("{} steps", number(value, 1, false))
        } else if rounded(value, 3) >= 0.1 {
            format!("{} steps", number(value, 2, false))
        } else {
            format!("{} steps", number(value, 3, false))
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if rounded(value, 1) >= 10.0 {
            tenths(value, false)
        } else if rounded(value, 2) >= 1.0 {
            number(value, 1, false)
        } else {
            number(value, 2, false)
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        steps_or_note_value(text)
    }

    fn hint(&self) -> &'static str {
        "16th-note steps or a note value (e.g. 3, 1.5, 1/8., 1/8t)"
    }
}

/// The sixteenth-note steps a whole note lasts.
const STEPS_PER_WHOLE: f64 = 16.0;

/// The steps a typed length stands for: a note value as [`NoteValue`] reads one, or a
/// number of steps. A minus sign before a note value makes it a length back in time,
/// as one is written.
fn steps_or_note_value(text: &str) -> Result<f32, Refusal> {
    let text = text.trim();
    match text.split_once('/') {
        Some((numerator, denominator)) => match numerator.strip_prefix('-') {
            Some(size) => note_value(size, denominator).map(|steps| -steps),
            None => note_value(numerator, denominator),
        },
        None => measured(text, &[Same(""), Same("steps"), Same("step")]),
    }
}

/// The steps a note value lasts, from what is either side of its stroke: `3/16` is
/// three, and a mark after it makes it a triplet or a dotted note. Each side is a
/// whole number in digits alone. A note that is no part of a whole, with nought over
/// the stroke or under it, is unreadable, and one too long for a number to hold is no
/// finite number, as a typed number is.
fn note_value(numerator: &str, denominator: &str) -> Result<f32, Refusal> {
    let marked = denominator
        .char_indices()
        .last()
        .and_then(|(at, ch)| Some((&denominator[..at], Mark::read(ch)?)));
    let (denominator, mark) = marked.unwrap_or((denominator, Mark::Plain));
    let (numerator, denominator) = (digits(numerator)?, digits(denominator)?);
    if numerator == 0.0 || denominator == 0.0 {
        return Err(Refusal::Unreadable);
    }
    let steps = length(numerator, denominator, mark);
    if steps.is_finite() {
        Ok(steps)
    } else {
        Err(Refusal::NotFinite)
    }
}

/// A whole number written in ASCII digits alone, with spaces around it or not.
fn digits(side: &str) -> Result<f64, Refusal> {
    let side = side.trim();
    if side.is_empty() || !side.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Refusal::Unreadable);
    }
    side.parse().map_err(|_| Refusal::Unreadable)
}

/// The steps `numerator/denominator` of a whole note lasts with `mark` after it, worked
/// out in double precision and given as the number nearest what that comes to: a length
/// whose parts are too long for a number to hold exactly is read as near as a number
/// holds it, and a length written in any of its forms (`1/12`, `1/8t`) reads as the
/// same number.
fn length(numerator: f64, denominator: f64, mark: Mark) -> f32 {
    let (times, per) = mark.ratio();
    (numerator * STEPS_PER_WHOLE * times as f64 / (denominator * per as f64)) as f32
}

/// What is written after a note value: nothing, a dot or a triplet's `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Plain,
    /// Half as long again as its note.
    Dotted,
    /// Two thirds as long as its note.
    Triplet,
}

impl Mark {
    const ALL: [Self; 3] = [Self::Plain, Self::Dotted, Self::Triplet];

    /// How many of its note a length with this mark lasts, as so many per so many.
    const fn ratio(self) -> (u64, u64) {
        match self {
            Self::Plain => (1, 1),
            Self::Dotted => (3, 2),
            Self::Triplet => (2, 3),
        }
    }

    /// The mark a character after a note value is, in either case.
    const fn read(ch: char) -> Option<Self> {
        match ch {
            '.' | 'd' | 'D' => Some(Self::Dotted),
            't' | 'T' => Some(Self::Triplet),
            _ => None,
        }
    }

    const fn written(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Dotted => ".",
            Self::Triplet => "t",
        }
    }
}

/// A length locked to the tempo, written as the note value it lasts, with no suffix.
/// A step is a sixteenth note.
///
/// A length that is a note is written as one: a step is `1/16`, two steps `1/8`,
/// sixteen `1/1` and thirty-two `2/1`. One half as long again as a note is dotted, with
/// a `.` after it: three steps are `1/8.`, six `1/4.`, twenty-four `1/1.` and three
/// quarters of a step `1/32.`. One two thirds as long as a note is a triplet, with a
/// `t` after it: four thirds of a step are `1/8t`. Any other length is written as the
/// part of a whole note it is, in lowest terms: `5/16`, `17/16`. A length that no such
/// part with each side below 2³² reads as exactly is written as its number of steps.
///
/// A note value is read as two whole numbers in ASCII digits with a stroke between
/// them, spaces around the stroke or not, and then a mark or none: `t` or `T` for a
/// triplet, and `.`, `d` or `D` for a dotted note, with a space before the mark or not
/// (`3/16`, `1 / 8t`, `1/4 D`). A number of steps is read as every unit reads a number,
/// bare or with `step` or `steps` after it in any case (`3`, `+3`, `1.5 steps`). A minus
/// sign before a note value is a length back in time, which no synced parameter holds
/// and which is written with one. Nothing else is read: a note value holds no other
/// sign, and a fraction is read only as a note value.
#[derive(Debug)]
pub struct NoteValue;

impl Unit for NoteValue {
    fn write(&self, value: f32, _: Span) -> String {
        let steps = value.abs();
        if !steps.is_finite() || steps == 0.0 {
            return number(value, 0, false);
        }
        let sign = if value < 0.0 { "-" } else { "" };
        match part_of_whole(steps) {
            Some((part, of)) => format!("{sign}{}", written_part(part, of)),
            None => format!("{value}"),
        }
    }

    fn read(&self, text: &str, _: Span) -> Result<f32, Refusal> {
        steps_or_note_value(text)
    }

    fn hint(&self) -> &'static str {
        "a note value or steps (e.g. 1/8, 1/8., 1/8t, 3)"
    }
}

/// The part of a whole note `steps` lasts, in lowest terms: the first of the fractions
/// that come nearer and nearer to it, by continued fractions, that is read as exactly
/// `steps`. Nothing when none with each side below 2³² is.
fn part_of_whole(steps: f32) -> Option<(u64, u64)> {
    let most = f64::from(u32::MAX);
    let mut rest = f64::from(steps) / STEPS_PER_WHOLE;
    let (mut part, mut part_before) = (1_u64, 0_u64);
    let (mut of, mut of_before) = (0_u64, 1_u64);
    for _ in 0..64 {
        let whole = rest.floor();
        if whole > most {
            return None;
        }
        let whole = whole as u64;
        (part, part_before) = (whole * part + part_before, part);
        (of, of_before) = (whole * of + of_before, of);
        if part as f64 > most || of as f64 > most {
            return None;
        }
        if length(part as f64, of as f64, Mark::Plain) == steps {
            return Some((part, of));
        }
        let over = rest - whole as f64;
        if over == 0.0 {
            return None;
        }
        rest = 1.0 / over;
    }
    None
}

/// How `part` of a whole note is written: as a note, dotted or a triplet where it is
/// one, and otherwise as the part it is.
fn written_part(part: u64, of: u64) -> String {
    Mark::ALL
        .into_iter()
        .find_map(|mark| {
            let (times, per) = mark.ratio();
            let (note, notes) = lowest_terms(part * per, of * times);
            let is_note =
                (note == 1 && notes.is_power_of_two()) || (notes == 1 && note.is_power_of_two());
            is_note.then(|| format!("{note}/{notes}{}", mark.written()))
        })
        .unwrap_or_else(|| format!("{part}/{of}"))
}

/// `part` of `of` in lowest terms.
const fn lowest_terms(part: u64, of: u64) -> (u64, u64) {
    let (mut a, mut b) = (part, of);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    (part / a, of / a)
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
            &[
                Same(""),
                Same("deg"),
                Same("d"),
                Same("degree"),
                Same("degrees"),
            ],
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
        tenths(value, false)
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

/// Bit depth: `12.0 bit`. At full depth nothing is reduced, and it reads `Off`,
/// which is read as the top of the dial.
#[derive(Debug)]
pub struct Bits;

impl Unit for Bits {
    fn write(&self, value: f32, _: Span) -> String {
        if f64::from(value) >= LOFI_BYPASS_BITS {
            "24 bit (Off)".into()
        } else {
            format!("{} bit", number(value, 1, false))
        }
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        if f64::from(value) >= LOFI_BYPASS_BITS {
            "Off".into()
        } else {
            format!("{}b", tenths(value, false))
        }
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        if text.eq_ignore_ascii_case("off") {
            return Ok(span.high.max(LOFI_BYPASS_BITS as f32));
        }
        bracketed(self, text, span, |text| {
            measured(text, &[Same(""), Same("bit"), Same("bits"), Same("b")])
        })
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
        format!("{}:1", number(value, 1, false))
    }

    fn write_short(&self, value: f32, _: Span) -> String {
        format!("{}:1", tenths(value, false))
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
        number(value, 2, false)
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
        number(value, self.decimals, self.signed)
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

    /// A frame in thousands, to a tenth below a hundred thousand: `24.1k`, `120k`.
    fn thousands(frame: usize) -> (String, usize) {
        let thousands = frame as f64 / 1_000.0;
        let decimals = if frame >= 99_950 { 0 } else { 1 };
        let text = format!("{thousands:.decimals$}");
        let read = text
            .parse::<f64>()
            .map_or(frame, |read| (read * 1_000.0).round() as usize);
        (format!("{text}k"), read)
    }

    /// A frame as it is typed: a whole number, or thousands with a `k` after them.
    fn typed(text: &str) -> Result<f32, Refusal> {
        if let Some(thousands) = text.strip_suffix(['k', 'K']) {
            let thousands: f64 = thousands.trim().parse().map_err(|_| Refusal::Unreadable)?;
            if !thousands.is_finite() || thousands < 0.0 {
                return Err(Refusal::Unreadable);
            }
            return Ok((thousands * 1_000.0).round() as f32);
        }
        text.parse::<usize>()
            .map(|frame| frame as f32)
            .map_err(|_| Refusal::Unreadable)
    }
}

impl Unit for Frames {
    fn write(&self, value: f32, _: Span) -> String {
        let frame = Self::frame(value);
        if self.is_end(frame) {
            "End".into()
        } else if self.length > 0 {
            let share = frame.min(self.length) as f32 / self.length as f32 * 100.0;
            format!("{frame} ({}%)", number(share, 0, false))
        } else {
            format!("{frame}")
        }
    }

    /// The frame as it fits inside a dial. In thousands from ten thousand up,
    /// unless that would read back as the end.
    fn write_short(&self, value: f32, _: Span) -> String {
        let frame = Self::frame(value);
        if self.is_end(frame) {
            return "End".into();
        }
        if frame >= 10_000 {
            let (text, read) = Self::thousands(frame);
            if !self.is_end(read) {
                return text;
            }
        }
        format!("{frame}")
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        if self.names_end && matches!(text.to_ascii_lowercase().as_str(), "end" | "full") {
            return Ok(self.length as f32);
        }
        bracketed(self, text, span, Self::typed)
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

/// A short list of supported values, each written, read and kept by the unit of what
/// they are.
#[derive(Debug)]
pub struct Listed {
    values: &'static [f32],
    unit: &'static (dyn Unit + Sync),
}

impl Listed {
    /// `values` in rising order, at least two, written by `unit`.
    ///
    /// # Panics
    ///
    /// When the list is not such a list. In a constant that stops the build.
    pub const fn new(values: &'static [f32], unit: &'static (dyn Unit + Sync)) -> Self {
        assert!(values.len() >= 2, "a list has at least two values");
        let mut at = 0;
        while at < values.len() {
            assert!(values[at].is_finite(), "a listed value is a number");
            assert!(at == 0 || values[at - 1] < values[at], "listed values rise");
            at += 1;
        }
        Self { values, unit }
    }

    pub const fn values(&self) -> &'static [f32] {
        self.values
    }
}

impl Unit for Listed {
    fn write(&self, value: f32, span: Span) -> String {
        self.unit.write(value, span)
    }

    fn write_short(&self, value: f32, span: Span) -> String {
        self.unit.write_short(value, span)
    }

    fn read(&self, text: &str, span: Span) -> Result<f32, Refusal> {
        self.unit.read(text, span)
    }

    fn hint(&self) -> &'static str {
        self.unit.hint()
    }

    fn keep(&self, value: f32) -> Kept<'static> {
        self.unit.keep(value)
    }

    fn kept(&self, kept: Kept<'_>) -> Result<f32, Refusal> {
        self.unit.kept(kept)
    }
}

impl Sequence for Listed {
    fn ends(&self) -> Span {
        Span::new(self.values[0], self.values[self.values.len() - 1])
    }

    fn step(&self, from: f32, by: i32) -> f32 {
        let last = self.values.len() as i32 - 1;
        let at = entry_index(self.values, from) as i32;
        self.values[at.saturating_add(by).clamp(0, last) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Direction, Spec, Step, Stride};

    const UNIT: Span = Span::new(0.0, 1.0);
    const WIDE: Span = Span::new(0.0, 2.0);
    const EITHER: Span = Span::new(-1.0, 1.0);

    const DIVISIONS: Listed = Listed::new(&[0.25, 0.5, 1.0, 2.0], &NoteValue);

    /// Lengths of every kind a note value is written as.
    const TIMES: Listed = Listed::new(
        &[
            0.5,
            2.0 / 3.0,
            0.75,
            1.0,
            4.0 / 3.0,
            1.5,
            5.0,
            16.0 / 3.0,
            6.0,
            17.0,
            64.0 / 3.0,
            24.0,
            32.0,
        ],
        &NoteValue,
    );

    /// Every unit, on a dial of the kind it is used on.
    fn every_unit() -> [Spec<'static>; 32] {
        let fine = Step::whole(1.0);
        [
            Spec::linear(-24.0, 12.0, &Decibels, fine),
            Spec::fader(&Gain, Step::decibels(1.0, 3.0)),
            Spec::logarithmic(30.0, 20_000.0, &Hertz, Step::ratio(1.1, 1.4)),
            Spec::logarithmic(0.01, 40.0, &Hertz, Step::ratio(1.1, 1.4)),
            Spec::linear(0.0, 2_000.0, &Milliseconds, Step::quanta(1.0, 5.0, 50.0)),
            Spec::logarithmic(0.1, 20_000.0, &Milliseconds, Step::ratio(1.1, 1.4)),
            Spec::linear(0.0, 30.0, &Seconds, fine),
            Spec::linear(0.0, 0.92, &Percent::PLAIN, Step::HUNDREDTHS),
            Spec::linear(0.0, 4.0, &Percent::PLAIN, Step::HUNDREDTHS),
            Spec::linear(-1.0, 1.0, &Percent::BIPOLAR, Step::HUNDREDTHS),
            Spec::linear(-1.0, 1.0, &Pan, Step::HUNDREDTHS),
            Spec::whole(-96.0, 96.0, &Semitones::WHOLE, fine),
            Spec::linear(-24.0, 24.0, &Semitones::FRACTIONAL, fine),
            Spec::linear(-100.0, 100.0, &Cents, fine),
            Spec::linear(0.0, 360.0, &Angle, fine),
            Spec::linear(-4.0, 4.0, &Octaves::PLAIN, fine),
            Spec::linear(-4.0, 4.0, &Octaves::OR_OFF, fine),
            Spec::whole(0.0, 127.0, &Note, Step::whole(12.0)),
            Spec::linear(0.5, 32.0, &Steps, fine),
            Spec::listed(&TIMES),
            Spec::whole(-64.0, 64.0, &Shift, fine),
            Spec::whole(-14.0, 14.0, &ScaleDegrees, fine),
            Spec::whole(1.0, 16.0, &Multiplier, fine),
            Spec::linear(20.0, 300.0, &Tempo, fine),
            Spec::linear(2.0, 24.0, &Bits, fine),
            Spec::logarithmic(1.0, 20.0, &Ratio, Step::ratio(1.1, 1.4)),
            Spec::logarithmic(0.1, 20.0, &Quality, Step::ratio(1.1, 1.4)),
            Spec::whole(0.0, 16.0, &Plain::COUNT, fine),
            Spec::linear(-1.0, 1.0, &Plain::SIGNED, fine),
            Spec::whole(
                0.0,
                48_000.0,
                &Frames {
                    length: 48_000,
                    names_end: true,
                },
                Step::add(192.0, 1_920.0),
            ),
            Spec::whole(
                0.0,
                250_000.0,
                &Frames {
                    length: 240_000,
                    names_end: false,
                },
                Step::add(1_000.0, 10_000.0),
            ),
            Spec::listed(&DIVISIONS),
        ]
    }

    #[test]
    fn every_unit_keeps_the_rules_of_a_specification() {
        let others = [
            Spec::SHARE,
            Spec::toggle(),
            Spec::choice::<cadence_dsp::filter::FilterMode>(),
        ];
        for spec in every_unit().into_iter().chain(others) {
            assert_eq!(crate::spec::laws::check(&spec), Ok(()), "{spec:?}");
        }
    }

    #[test]
    fn a_number_that_rounds_to_zero_has_no_sign() {
        let [decibels, gain, ..] = every_unit();
        let cases = [
            (decibels, -0.04, "0.0 dB", "0.0"),
            (gain, db_to_lin(-0.04), "0.0 dB", "0.0"),
            (
                Spec::linear(-24.0, 24.0, &Semitones::FRACTIONAL, Step::whole(1.0)),
                -0.04,
                "0.0 st",
                "0st",
            ),
            (
                Spec::linear(-100.0, 100.0, &Cents, Step::whole(1.0)),
                -0.4,
                "0 ct",
                "0c",
            ),
            (
                Spec::linear(-4.0, 4.0, &Octaves::PLAIN, Step::whole(1.0)),
                -0.001,
                "0.00 oct",
                "0.0",
            ),
            (
                Spec::linear(-1.0, 1.0, &Plain::SIGNED, Step::whole(1.0)),
                -0.001,
                "0.00",
                "0.00",
            ),
            (
                Spec::linear(-1.0, 1.0, &Percent::BIPOLAR, Step::HUNDREDTHS),
                -0.004,
                "0%",
                "0%",
            ),
            (Spec::SHARE, -0.0, "0%", "0%"),
            (
                Spec::linear(0.0, 500.0, &Milliseconds, Step::whole(1.0)),
                -0.0,
                "0.00 ms",
                "0.00ms",
            ),
            (
                Spec::whole(-64.0, 64.0, &Shift, Step::whole(1.0)),
                -0.4,
                "0",
                "0",
            ),
            (
                Spec::whole(-14.0, 14.0, &ScaleDegrees, Step::whole(1.0)),
                -0.0,
                "0 deg",
                "0d",
            ),
        ];
        for (spec, value, full, short) in cases {
            assert_eq!(
                (spec.write(value), spec.write_short(value)),
                (full.to_owned(), short.to_owned()),
                "{spec:?}"
            );
        }
        assert_eq!(Gain::level(1.0), "0.0");
        assert_eq!(Gain::level(db_to_lin(0.5)), "+0.5");
    }

    #[test]
    fn a_share_is_read_by_one_rule_on_every_dial_that_takes_one() {
        let percent = Spec::linear(-1.0, 1.0, &Percent::BIPOLAR, Step::HUNDREDTHS);
        let pan = Spec::linear(-1.0, 1.0, &Pan, Step::HUNDREDTHS);
        let fader = Spec::fader(&Gain, Step::decibels(1.0, 3.0));
        for (text, share) in [
            ("50", 0.5),
            ("50%", 0.5),
            ("0.5", 0.5),
            ("5e-1", 0.5),
            ("1", 0.01),
            ("1.0", 1.0),
        ] {
            assert_eq!(percent.read(text), Ok(share), "{text}");
            assert_eq!(pan.read(text), Ok(share), "{text}");
            assert_eq!(pan.read(&format!("R{text}")), Ok(share), "{text}");
        }
        // A gain is typed in decibels, so a share of it carries its `%`.
        for (text, gain) in [("50%", 0.5), ("0.5%", 0.005), ("200%", 2.0)] {
            assert_eq!(fader.read(text), Ok(gain), "{text}");
        }
        assert_eq!(percent.read("50 hz"), Err(Refusal::WrongUnit));
        assert_eq!(fader.read("50 hz%"), Err(Refusal::WrongUnit));
    }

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
    fn hertz_keeps_three_figures_and_two_inside_a_dial() {
        let cases = [
            (0.0125, "0.0125 Hz", "0.013"),
            (0.054_37, "0.0544 Hz", "0.054"),
            (0.35, "0.350 Hz", "0.35"),
            (2.6667, "2.67 Hz", "2.7"),
            (12.5, "12.5 Hz", "13"),
            (20.0, "20 Hz", "20"),
            (840.0, "840 Hz", "840"),
            (1_430.0, "1.43 kHz", "1.4k"),
            (12_400.0, "12.40 kHz", "12k"),
        ];
        for (value, full, short) in cases {
            let written = (Hertz.write(value, UNIT), Hertz.write_short(value, UNIT));
            assert_eq!(written, (full.to_owned(), short.to_owned()), "{value}");
        }
    }

    #[test]
    fn a_time_keeps_a_millisecond_below_ten_seconds_and_a_hundredth_below_one() {
        let cases = [
            (0.1122, "0.11 ms", "0.11ms"),
            (2.5, "2.5 ms", "2.5ms"),
            (25.0, "25.0 ms", "25ms"),
            (1_995.0, "1.995 s", "2.00s"),
            (1_950.0, "1.950 s", "1.95s"),
            (12_500.0, "12.50 s", "12.5s"),
        ];
        for (value, full, short) in cases {
            let written = (
                Milliseconds.write(value, UNIT),
                Milliseconds.write_short(value, UNIT),
            );
            assert_eq!(written, (full.to_owned(), short.to_owned()), "{value}");
        }
        assert_eq!(Seconds.write_short(11.5, UNIT), "11.5s");
        assert_eq!(Seconds.write_short(2.5, UNIT), "2.50s");
        assert_eq!(Seconds.write(2.25, UNIT), "2.25 s");
        assert_eq!(Seconds.write(0.05, UNIT), "0.05 s");
        // A value that rounds to a second at a tenth of a millisecond is written as a
        // second, and one that rounds below it in milliseconds.
        assert_eq!(Milliseconds.write(999.9, UNIT), "999.9 ms");
        assert_eq!(Milliseconds.write(999.949_95, UNIT), "1.000 s");
    }

    #[test]
    fn a_value_is_written_in_the_band_its_rounded_figure_falls_in() {
        type Form = fn(&dyn Unit, f32, Span) -> String;
        const FULL: Form = |unit, value, span| unit.write(value, span);
        const SHORT: Form = |unit, value, span| unit.write_short(value, span);
        // Each unit with bands, and the values its bands part at in full and inside a
        // dial.
        let bands: [(&dyn Unit, &[f32], &[f32]); 6] = [
            (
                &Hertz,
                &[999.5, 99.95, 9.995, 0.9995, 0.099_95],
                &[9_950.0, 999.5, 9.95, 0.995, 0.0995],
            ),
            (
                &Milliseconds,
                &[9_999.5, 999.95, 0.995],
                &[99_950.0, 9_995.0, 999.5, 9.95, 0.995],
            ),
            (&Seconds, &[], &[99.95, 9.995]),
            (&Steps, &[9.995, 0.0995], &[9.95, 0.995]),
            (
                &Octaves::OR_OFF,
                &[0.005, -0.005],
                &[0.005, -0.005, 0.095, -0.095, 0.05, -0.05],
            ),
            (&Octaves::PLAIN, &[0.005, -0.005], &[0.05, -0.05]),
        ];
        let span = Span::new(0.0, 100_000.0);
        for (unit, full, short) in bands {
            for (form, edges) in [(FULL, full), (SHORT, short)] {
                for &edge in edges {
                    let mut value = edge;
                    for _ in 0..64 {
                        value = value.next_down();
                    }
                    for _ in 0..128 {
                        let text = form(unit, value, span);
                        let read = unit.read(&text, span);
                        let again = read.map(|read| form(unit, read, span));
                        assert_eq!(again, Ok(text.clone()), "{unit:?} {value} {text}");
                        value = value.next_up();
                    }
                }
            }
        }
    }

    #[test]
    fn a_half_is_written_on_the_side_a_nudge_takes_it_to() {
        // A share of 2.5% is between two hundredths; a nudge snaps it up to 3% first.
        let share = Spec::SHARE;
        assert_eq!(share.write(0.025), "3%");
        assert_eq!(share.nudge(0.025, Direction::Down, Stride::Fine), 0.02);
        assert_eq!(share.write(0.015), "2%");
        // A number too large for a half of its last place is written as it is.
        let wide = Plain {
            decimals: 2,
            signed: false,
        };
        assert_eq!(wide.write(480_001.5, Span::new(0.0, 1e6)), "480001.50");
        // A half is rounded away from zero however many cells there are below that.
        let tenth = Plain {
            decimals: 1,
            signed: true,
        };
        assert_eq!(tenth.write(100.25, Span::new(-1e6, 1e6)), "+100.3");
        assert_eq!(tenth.write(-100.25, Span::new(-1e6, 1e6)), "-100.3");
        // Whether a number is whole is read from the tenth it is written to.
        let trim = Spec::linear(-24.0, 12.0, &Decibels, Step::quanta(2.0, 1.0, 4.0));
        assert_eq!(trim.write_short(-10.95), "-11");
        assert_eq!(trim.write_short(-10.94), "-10.9");
        assert_eq!(trim.read(&trim.write_short(-10.95)), Ok(-11.0));
        let span = Span::new(0.0, 300.0);
        for (unit, value, whole, tenth) in [
            (&Bits as &dyn Unit, 7.96, "8b", "7.9b"),
            (&Tempo, 127.96, "128", "127.9"),
            (&Ratio, 3.96, "4:1", "3.9:1"),
        ] {
            assert_eq!(unit.write_short(value, span), whole, "{unit:?}");
            assert_eq!(unit.write_short(value - 0.02, span), tenth, "{unit:?}");
            let read = unit.read(whole, span);
            assert_eq!(
                read.map(|read| unit.write_short(read, span)),
                Ok(whole.into())
            );
        }
        assert_eq!(Tempo.write(127.96, span), "128 BPM");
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
        // What follows a side, and a number alone, is read as any share is.
        assert_eq!(Pan.read("R0.5", EITHER), Ok(0.5));
        assert_eq!(Pan.read("50", EITHER), Ok(0.5));
        assert_eq!(Pan.read("-0.5", EITHER), Ok(-0.5));
        assert_eq!(Pan.read("L-50", EITHER), Err(Refusal::Unreadable));
        assert_eq!(Pan.read("L50hz", EITHER), Err(Refusal::WrongUnit));
        assert_eq!(Pan.write(-0.5, EITHER), "L50");
        assert_eq!(Pan.write(0.0, EITHER), "Center");
        assert_eq!(Pan.write_short(0.0, EITHER), "C");
        // The centre is what is written as no share of either side, and no wider.
        assert_eq!(Pan.write(0.004, EITHER), "Center");
        assert_eq!(Pan.write(-0.006, EITHER), "L1");
        assert_eq!(Pan.write_short(0.006, EITHER), "R1");
    }

    #[test]
    fn octaves_are_off_where_they_are_written_as_nought() {
        let span = Span::new(-4.0, 4.0);
        assert_eq!(Octaves::OR_OFF.write(0.004, span), "Off");
        assert_eq!(Octaves::OR_OFF.write(-0.006, span), "-0.01 oct");
        assert_eq!(Octaves::PLAIN.write(0.004, span), "0.00 oct");
        // A dial says Off only for an amount that is off, and shows any other amount
        // to the hundredth while it rounds to less than a tenth.
        for (value, dial) in [
            (0.004, "Off"),
            (0.04, "+0.04"),
            (-0.04, "-0.04"),
            (0.006, "+0.01"),
            (0.049_999_8, "+0.05"),
            (0.05, "+0.05"),
            (-0.05, "-0.05"),
            (0.094_9, "+0.09"),
            (0.095, "+0.1"),
            (0.1, "+0.1"),
            (-0.1, "-0.1"),
        ] {
            assert_eq!(Octaves::OR_OFF.write_short(value, span), dial, "{value}");
            let read = Octaves::OR_OFF.read(dial, span);
            let again = read.map(|read| Octaves::OR_OFF.write_short(read, span));
            assert_eq!(again, Ok(dial.to_owned()), "{value}");
        }
        assert_eq!(Octaves::PLAIN.write_short(0.04, span), "0.0");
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
        assert_eq!(Gain.read("50 hz%", span), Err(Refusal::WrongUnit));
        assert_eq!(Gain.read("6db%", span), Err(Refusal::WrongUnit));
        assert_eq!(Gain.write_short(0.0, span), "-inf");
    }

    #[test]
    fn a_level_never_reads_minus_zero_and_silence_reads_minus_infinity() {
        for silent in [0.0, LIN_FLOOR as f32, -1.0, f32::NAN] {
            assert_eq!(Gain::level(silent), "-inf");
        }
        assert_eq!(Gain::level(1.0), "0.0");
        assert_eq!(Gain::level(db_to_lin(-0.02)), "0.0");
        assert_eq!(Gain::level(db_to_lin(-6.0)), "-6.0");
        assert_eq!(Gain::level(db_to_lin(6.0)), "+6.0");
        assert_eq!(Gain::level_in_columns(0.0), "  -inf");
        assert_eq!(Gain::level_in_columns(db_to_lin(-18.4)), " -18.4");
        let span = Span::new(0.0, 2.0);
        assert_eq!(Gain.write(0.0, span), "-inf dB");
        assert_eq!(Gain.write(1.0, span), "0.0 dB");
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
    fn a_list_ends_at_its_first_and_last_entry_however_far_it_is_stepped() {
        use crate::spec::Sequence;
        assert_eq!(DIVISIONS.ends(), Span::new(0.25, 2.0));
        for from in [0.25, 1.0, 2.0] {
            assert_eq!(DIVISIONS.step(from, i32::MAX), 2.0, "{from}");
            assert_eq!(DIVISIONS.step(from, -i32::MAX), 0.25, "{from}");
        }
        assert_eq!(DIVISIONS.step(0.5, 1), 1.0);
        assert_eq!(DIVISIONS.step(0.5, -1), 0.25);
    }

    #[test]
    fn a_length_is_written_as_a_note_a_dotted_note_a_triplet_or_a_part_of_a_whole() {
        for (steps, text) in [
            (0.25, "1/64"),
            (0.5, "1/32"),
            (1.0, "1/16"),
            (2.0, "1/8"),
            (4.0, "1/4"),
            (8.0, "1/2"),
            (16.0, "1/1"),
            (32.0, "2/1"),
            (64.0, "4/1"),
            (0.75, "1/32."),
            (1.5, "1/16."),
            (3.0, "1/8."),
            (6.0, "1/4."),
            (12.0, "1/2."),
            (24.0, "1/1."),
            (48.0, "2/1."),
            (1.0 / 3.0, "1/32t"),
            (2.0 / 3.0, "1/16t"),
            (4.0 / 3.0, "1/8t"),
            (8.0 / 3.0, "1/4t"),
            (16.0 / 3.0, "1/2t"),
            (32.0 / 3.0, "1/1t"),
            (64.0 / 3.0, "2/1t"),
            (5.0, "5/16"),
            (9.0, "9/16"),
            (17.0, "17/16"),
            (20.0 / 3.0, "5/12"),
            (1.25, "5/64"),
            (1.1, "11/160"),
            (0.1, "1/160"),
            (-1.0, "-1/16"),
            (-4.0 / 3.0, "-1/8t"),
            (-3.0, "-1/8."),
        ] {
            let written = (
                NoteValue.write(steps, WIDE),
                NoteValue.write_short(steps, WIDE),
            );
            assert_eq!(written, (text.to_owned(), text.to_owned()), "{steps}");
            assert_eq!(NoteValue.read(text, WIDE), Ok(steps), "{text}");
        }
    }

    #[test]
    fn a_length_a_hair_from_a_note_is_written_as_the_length_it_is() {
        for note in [0.75, 1.5, 2.0, 3.0, 4.0 / 3.0, 16.0_f32] {
            let written = NoteValue.write(note, WIDE);
            for beside in [note.next_down(), note.next_up()] {
                let text = NoteValue.write(beside, WIDE);
                assert_ne!(text, written, "{beside}");
                assert_eq!(NoteValue.read(&text, WIDE), Ok(beside), "{text}");
            }
        }
    }

    #[test]
    fn a_length_no_part_of_a_whole_reads_as_is_written_as_its_steps() {
        for (steps, text) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1e12, "1000000000000"),
            (-1e12, "-1000000000000"),
            (1e-12, "0.000000000001"),
        ] {
            assert_eq!(NoteValue.write(steps, WIDE), text, "{steps}");
            assert_eq!(NoteValue.read(text, WIDE), Ok(steps), "{text}");
        }
        assert_eq!(NoteValue.write(f32::NAN, WIDE), "NaN");
        assert_eq!(NoteValue.write(f32::INFINITY, WIDE), "inf");
    }

    #[test]
    fn a_length_is_read_as_a_note_value_with_its_mark_or_as_steps() {
        for (text, steps) in [
            ("3/16", 3.0),
            (" 3 / 16 ", 3.0),
            ("03/016", 3.0),
            ("1/8", 2.0),
            ("2/1", 32.0),
            ("1/8t", 4.0 / 3.0),
            ("1/8T", 4.0 / 3.0),
            ("1/8 t", 4.0 / 3.0),
            ("1/12", 4.0 / 3.0),
            ("1/8.", 3.0),
            ("1/8d", 3.0),
            ("1/8D", 3.0),
            ("1/8 .", 3.0),
            ("3/16", 3.0),
            ("1/16.", 1.5),
            ("3/16.", 4.5),
            ("3", 3.0),
            ("+3", 3.0),
            ("1.5", 1.5),
            ("1 step", 1.0),
            ("2 steps", 2.0),
            ("2 STEPS", 2.0),
            // No length a synced parameter holds is negative, and one written so is
            // read as it is written.
            ("-1/16", -1.0),
            ("-1/8t", -4.0 / 3.0),
            ("-3", -3.0),
            ("0", 0.0),
            // A length whose parts are too long for a number to hold exactly is read as
            // the number nearest it: 56635401 dotted thirtieths are 45308320.8 steps.
            ("56635401/30.", 45_308_320.0),
        ] {
            assert_eq!(NoteValue.read(text, WIDE), Ok(steps), "{text}");
        }
        for (text, refusal) in [
            ("1/0", Refusal::Unreadable),
            ("0/0", Refusal::Unreadable),
            ("0/8", Refusal::Unreadable),
            ("0 / 1", Refusal::Unreadable),
            ("0/8t", Refusal::Unreadable),
            ("-0/8", Refusal::Unreadable),
            ("1/0t", Refusal::Unreadable),
            ("/16", Refusal::Unreadable),
            ("3/", Refusal::Unreadable),
            ("3/t", Refusal::Unreadable),
            ("3/16x", Refusal::Unreadable),
            ("1/4..", Refusal::Unreadable),
            ("1/8t.", Refusal::Unreadable),
            ("1/8tt", Refusal::Unreadable),
            ("1/2/4", Refusal::Unreadable),
            ("--1/16", Refusal::Unreadable),
            ("+1/4", Refusal::Unreadable),
            ("1/+4", Refusal::Unreadable),
            ("1/-4", Refusal::Unreadable),
            ("1.5/16", Refusal::Unreadable),
            ("1/1.5", Refusal::Unreadable),
            ("1e2/4", Refusal::Unreadable),
            ("\u{0661}/\u{0664}", Refusal::Unreadable),
            ("3t", Refusal::WrongUnit),
            ("3 bars", Refusal::WrongUnit),
            ("2st", Refusal::WrongUnit),
        ] {
            assert_eq!(NoteValue.read(text, WIDE), Err(refusal), "{text}");
        }
    }

    #[test]
    fn a_length_too_long_or_short_to_hold_is_refused_alike_as_a_note_value_or_steps() {
        let time = Spec::listed(&TIMES);
        let out = Err(Refusal::OutOfRange(time.span()));
        let ten_to_the = |zeros: usize| format!("1{}", "0".repeat(zeros));
        for (note, steps) in [
            ("4294967296/1".to_owned(), "68719476736".to_owned()),
            ("99999999999/16".to_owned(), "99999999999".to_owned()),
            ("1/99999999999".to_owned(), "0.00000000016".to_owned()),
            (format!("{}/16", ten_to_the(400)), ten_to_the(400)),
            (
                format!("1/{}", ten_to_the(400)),
                format!("0.{}", ten_to_the(400)),
            ),
        ] {
            let refused = time.read(&note);
            assert!(refused.is_err(), "{note}");
            assert_eq!(refused, time.read(&steps), "{note}");
        }
        assert_eq!(time.read("99999999999/16"), out);
        assert_eq!(
            time.read(&format!("{}/16", ten_to_the(400))),
            Err(Refusal::NotFinite)
        );
    }

    #[test]
    fn steps_are_read_bare_by_name_or_as_a_note_fraction() {
        let span = Span::new(0.5, 32.0);
        for (text, steps) in [
            ("3", 3.0),
            ("1.5", 1.5),
            ("1 step", 1.0),
            ("0.75 steps", 0.75),
            ("3/16", 3.0),
            ("1/8", 2.0),
            ("1/4.", 6.0),
        ] {
            assert_eq!(Steps.read(text, span), Ok(steps), "{text}");
        }
        assert_eq!(Steps.read("1/0", span), Err(Refusal::Unreadable));
        for (steps, text) in [
            (0.0557, "0.056 steps"),
            (0.75, "0.75 steps"),
            (12.5, "12.5 steps"),
        ] {
            assert_eq!(Steps.write(steps, span), text);
        }
        // Inside a dial a count of steps is bare; its unit is shown with the value in full.
        for (steps, text) in [
            (0.05, "0.05"),
            (0.5, "0.50"),
            (3.0, "3.0"),
            (12.0, "12"),
            (12.5, "12.5"),
        ] {
            assert_eq!(Steps.write_short(steps, span), text);
        }
    }

    #[test]
    fn st_is_semitones_and_no_other_unit() {
        assert_eq!(
            Semitones::WHOLE.read("2st", Span::new(-24.0, 24.0)),
            Ok(2.0)
        );
        assert_eq!(Steps.read("2st", WIDE), Err(Refusal::WrongUnit));
        // Every dial that reads `st` reads it as semitones.
        for spec in every_unit() {
            if let Ok(value) = spec.read("2st") {
                assert_eq!(spec.read("2 semitones"), Ok(value), "{spec:?}");
            }
        }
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
