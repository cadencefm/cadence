//! How a parameter's value is written and read: decibels, hertz, milliseconds, pan, percent and note names.
use crate::control::InstrumentParam;
use crate::note::parse_root_midi;
use crate::rack::types::RackPatch;
use anyhow::anyhow;
use anyhow::ensure;
use anyhow::Context;
use anyhow::Result;
use cadence_dsp::gain::MAX_CHANNEL_GAIN;
use cadence_dsp::gain::MAX_CHANNEL_GAIN_CEILING_DB;
use cadence_dsp::math::db_to_lin;
use std::ops::RangeInclusive;

/// Unified parameter metadata shared by instrument Rack and Sample views.
#[derive(Clone, Debug)]
pub struct ParamDescriptor {
    pub id: usize,
    pub module: &'static str,
    pub name: &'static str,
    pub display: String,
    /// `0.0..=1.0` normalized value for rendering sliders/gauges.
    pub normalized: f32,
}

/// Validate a human-authored entity name: non-empty after trimming, bounded total character
/// length (`1..=max_chars`, preventing unbounded whitespace-padding payloads), and free of
/// control characters.
pub fn validate_entity_name(name: &str, max_chars: usize, kind: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= max_chars
            && !name.chars().any(char::is_control),
        "{kind} name must be 1..={max_chars} printable characters"
    );
    Ok(())
}

/// Parse a MIDI note number (`0..=127`) or note name (`C4`, `F#3`, `Bb2`).
pub fn parse_midi_note(raw: &str) -> Result<u8> {
    let trimmed = raw.trim();
    ensure!(
        !trimmed.is_empty(),
        "Expected a note name such as C4 or MIDI 0..127"
    );
    if let Ok(midi) = trimmed.parse::<u8>() {
        ensure!(midi <= 127, "MIDI note must be within 0..=127");
        Ok(midi)
    } else {
        parse_root_midi(trimmed).context("Expected a note name such as C4 or MIDI 0..127")
    }
}

/// Parse a percentage or unit-decimal ratio (`40`, `40%`, `0.4`, `150%`, `1.5`) and enforce
/// that it falls within `bounds`.
pub fn parse_percent_in(raw: &str, bounds: &RangeInclusive<f32>, label: &str) -> Result<f32> {
    let value = parse_percent_or_unit(raw).with_context(|| {
        format!(
            "{label} expects a ratio or percentage within {:.0}%..={:.0}%",
            bounds.start() * 100.0,
            bounds.end() * 100.0
        )
    })?;
    ensure!(
        value.is_finite() && bounds.contains(&value),
        "{label} must be within {:.0}%..={:.0}%",
        bounds.start() * 100.0,
        bounds.end() * 100.0
    );
    Ok(if value == 0.0 { 0.0 } else { value })
}

pub(crate) fn parse_midi_or_note(raw: &str) -> Result<f32> {
    Ok(f32::from(parse_midi_note(raw)?))
}

pub fn format_pan(pan: f32) -> String {
    if pan.abs() < 0.02 {
        "Center".into()
    } else if pan < 0.0 {
        format!("L{:.0}", -pan * 100.0)
    } else {
        format!("R{:.0}", pan * 100.0)
    }
}

/// Parse a stereo pan value (`-1.0..=1.0`) from center, L/R, percentage, or decimal text.
pub fn parse_pan(raw: &str) -> Result<f32> {
    const ERR: &str = "Pan must be within -1.0..1.0, -100%..100%, or L100..C..R100";
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "{ERR}");
    let lower = trimmed.to_ascii_lowercase();
    let v = if matches!(lower.as_str(), "c" | "center") {
        0.0
    } else if let Some(rest) = lower.strip_prefix('l') {
        let num = rest.trim().strip_suffix('%').unwrap_or(rest.trim()).trim();
        let mag: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
        ensure!(mag.is_finite() && (0.0..=100.0).contains(&mag), "{ERR}");
        -(mag / 100.0)
    } else if let Some(rest) = lower.strip_prefix('r') {
        let num = rest.trim().strip_suffix('%').unwrap_or(rest.trim()).trim();
        let mag: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
        ensure!(mag.is_finite() && (0.0..=100.0).contains(&mag), "{ERR}");
        mag / 100.0
    } else if let Some(pct) = trimmed.strip_suffix('%') {
        pct.trim().parse::<f32>().map_err(|_| anyhow!("{ERR}"))? / 100.0
    } else {
        trimmed.parse::<f32>().map_err(|_| anyhow!("{ERR}"))?
    };
    ensure!(v.is_finite() && (-1.0..=1.0).contains(&v), "{ERR}");
    Ok(if v == 0.0 { 0.0 } else { v })
}

/// Parse a native channel strip gain (`0.0..=MAX_CHANNEL_GAIN`) from decibels (bare or `dB`)
/// or linear percentage (`0%..200%`).
pub fn parse_channel_gain(raw: &str) -> Result<f32> {
    const ERR: &str = "Channel gain must be within -inf..+6.0 dB (or 0%..200%)";
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "{ERR}");
    if let Some(pct) = trimmed.strip_suffix('%') {
        let n: f32 = pct.trim().parse().map_err(|_| anyhow!("{ERR}"))?;
        let lin = n / 100.0;
        ensure!(
            n.is_finite() && lin.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&lin),
            "{ERR}"
        );
        return Ok(if lin == 0.0 { 0.0 } else { lin });
    }
    let lower = trimmed.to_ascii_lowercase();
    let num = lower.strip_suffix("db").unwrap_or(&lower).trim();
    if num == "-inf" {
        return Ok(0.0);
    }
    let db: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
    ensure!(db.is_finite() && db <= MAX_CHANNEL_GAIN_CEILING_DB, "{ERR}");
    let lin = if db == 0.0 { 1.0 } else { db_to_lin(db) };
    ensure!(
        lin.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&lin),
        "{ERR}"
    );
    Ok(if lin == 0.0 { 0.0 } else { lin })
}

pub fn format_hz(hz: f32) -> String {
    let abs = hz.abs();
    if abs >= 999.5 {
        format!("{:.2} kHz", hz / 1_000.0)
    } else if abs < 9.995 {
        format!("{hz:.2} Hz")
    } else if abs < 99.95 && (hz - hz.round()).abs() >= 0.05 {
        format!("{hz:.1} Hz")
    } else {
        format!("{hz:.0} Hz")
    }
}

pub fn format_db(v: f32) -> String {
    if v.abs() < 0.05 {
        "0.0 dB".into()
    } else {
        format!("{v:+.1} dB")
    }
}

pub fn format_ms(v: f32) -> String {
    if v >= 1_000.0 {
        format!("{:.2} s", v / 1_000.0)
    } else {
        format!("{v:.1} ms")
    }
}

pub fn format_compact_pan(pan: f32) -> String {
    if pan.abs() < 0.02 {
        "C".into()
    } else if pan < 0.0 {
        format!("L{:.0}", -pan * 100.0)
    } else {
        format!("R{:.0}", pan * 100.0)
    }
}

pub fn format_compact_hz(hz: f32) -> String {
    let abs = hz.abs();
    if abs >= 999.5 {
        let khz = hz / 1_000.0;
        if khz.abs() >= 10.0 {
            format!("{khz:.0}k")
        } else {
            format!("{khz:.1}k")
        }
    } else if abs >= 10.0 {
        format!("{hz:.0}")
    } else if abs >= 1.0 {
        format!("{hz:.1}")
    } else if abs >= 0.005 {
        format!("{hz:.2}")
    } else {
        "0".into()
    }
}

pub fn format_compact_ms(ms: f32) -> String {
    if ms >= 1_000.0 {
        format_compact_seconds(ms / 1_000.0)
    } else if ms >= 10.0 {
        format!("{ms:.0}ms")
    } else {
        format!("{ms:.1}ms")
    }
}

pub fn format_compact_seconds(s: f32) -> String {
    if s >= 10.0 {
        format!("{s:.0}s")
    } else {
        format!("{s:.1}s")
    }
}

pub fn format_compact_db(v: f32) -> String {
    if v.abs() < 0.05 {
        "0.0".into()
    } else if (v - v.round()).abs() < 0.05 {
        format!("{v:+.0}")
    } else {
        format!("{v:+.1}")
    }
}

pub fn format_compact_semitones(st: f32) -> String {
    if st.abs() < 0.05 {
        "0st".into()
    } else if (st - st.round()).abs() < 0.05 {
        format!("{st:+.0}st")
    } else {
        format!("{st:+.1}")
    }
}

pub fn format_compact_cents(ct: f32) -> String {
    format!("{ct:+.0}c")
}

pub fn format_compact_octaves(oct: f32) -> String {
    if oct.abs() < 0.05 {
        "0.0".into()
    } else {
        format!("{oct:+.1}")
    }
}

pub fn format_compact_bits(bits: f32) -> String {
    if (bits - bits.round()).abs() < 0.05 {
        format!("{bits:.0}b")
    } else {
        format!("{bits:.1}b")
    }
}

pub fn format_compact_steps(steps: f32) -> String {
    if steps.abs() >= 10.0 {
        if (steps - steps.round()).abs() < 0.05 {
            format!("{steps:.0}st")
        } else {
            format!("{steps:.1}")
        }
    } else {
        format!("{steps:.1}st")
    }
}

pub fn format_compact_ratio(ratio: f32) -> String {
    if (ratio - ratio.round()).abs() < 0.05 {
        format!("{ratio:.0}:1")
    } else {
        format!("{ratio:.1}:1")
    }
}

pub fn format_compact_frames(frames: usize) -> String {
    if frames >= 100_000 {
        format!("{:.0}k", frames as f64 / 1_000.0)
    } else if frames >= 10_000 {
        format!("{:.1}k", frames as f64 / 1_000.0)
    } else {
        format!("{frames}")
    }
}

pub fn parse_db(raw: &str) -> Result<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let val = lower
        .strip_suffix("db")
        .unwrap_or(&lower)
        .trim()
        .parse::<f32>()
        .with_context(|| format!("Invalid dB value '{raw}'"))?;
    ensure!(val.is_finite(), "Invalid dB value '{raw}'");
    Ok(if val == 0.0 { 0.0 } else { val })
}

pub fn parse_hz(raw: &str) -> Result<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let val = if let Some(v) = lower.strip_suffix("khz") {
        v.trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid Hz value '{raw}'"))?
            * 1000.0
    } else {
        lower
            .strip_suffix("hz")
            .unwrap_or(&lower)
            .trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid Hz value '{raw}'"))?
    };
    ensure!(val.is_finite(), "Invalid Hz value '{raw}'");
    Ok(if val == 0.0 { 0.0 } else { val })
}

pub fn parse_ms(raw: &str) -> Result<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let val = if let Some(v) = lower.strip_suffix("ms") {
        v.trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid ms value '{raw}'"))?
    } else if let Some(v) = lower.strip_suffix('s') {
        v.trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid ms value '{raw}'"))?
            * 1000.0
    } else {
        lower
            .parse::<f32>()
            .with_context(|| format!("Invalid ms value '{raw}'"))?
    };
    ensure!(val.is_finite(), "Invalid ms value '{raw}'");
    Ok(if val == 0.0 { 0.0 } else { val })
}

/// A bare integer means a percentage on a percent dial but a unit value
/// in a normalized curve. Preserve that distinction until the field is known.
struct RatioInput {
    value: f32,
    percent: bool,
    decimal: bool,
}

impl RatioInput {
    fn parse(raw: &str) -> Result<Self> {
        let text = raw.trim();
        let percent = text.strip_suffix('%');
        let number = percent.unwrap_or(text).trim();
        let value = number.parse::<f32>()?;
        ensure!(value.is_finite(), "Value must be finite");
        Ok(Self {
            value: if value == 0.0 { 0.0 } else { value },
            percent: percent.is_some(),
            decimal: number.contains('.'),
        })
    }

    fn on_percent_dial(self, unit_limit: f32) -> f32 {
        if !self.percent && self.decimal && self.value.abs() <= unit_limit {
            self.value
        } else {
            self.value / 100.0
        }
    }
}

/// Parse a literal normalized value. Bare `1` is full-scale and `1%` is 0.01.
pub fn parse_normalized(raw: &str) -> Result<f32> {
    let input = RatioInput::parse(raw)?;
    let scale = if input.percent { 100.0 } else { 1.0 };
    ensure!(
        (0.0..=scale).contains(&input.value),
        "Value must be within 0..1 or 0%..100%"
    );
    Ok(input.value / scale)
}

/// A bounded percent dial accepts `40`, `40%` or `0.4`. Bare `1` means 1%, `1.0` means 100%.
pub fn parse_percent(raw: &str) -> Result<f32> {
    const MSG: &str = "Value must be 0%..100% (e.g. 40, 40%, or 0.4)";
    let input = RatioInput::parse(raw).context(MSG)?;
    ensure!((0.0..=100.0).contains(&input.value), "{MSG}");
    Ok(input.on_percent_dial(1.0))
}

/// Signed or extended-range dial. A decimal through ±2.0 is a unit value,
/// while `150` and `150%` both mean 1.5. The caller enforces the domain bounds.
pub fn parse_percent_or_unit(raw: &str) -> Result<f32> {
    Ok(RatioInput::parse(raw)?.on_percent_dial(2.0))
}

/// Snap `current` onto a `1/scale` grid and step by `fine_units` or `coarse_units` grid cells.
#[inline]
pub(crate) fn nudge_quantized(
    current: f32,
    dir: i8,
    scale: f32,
    fine_units: f32,
    coarse_units: f32,
    coarse: bool,
) -> f32 {
    let step = if coarse { coarse_units } else { fine_units };
    ((current * scale).round() + f32::from(dir) * step) / scale
}

/// Step a positive log-domain parameter multiplicatively by `fine_factor` or `coarse_factor`.
#[inline]
pub(crate) fn nudge_log(
    current: f32,
    dir: i8,
    fine_factor: f32,
    coarse_factor: f32,
    coarse: bool,
) -> f32 {
    let factor = if coarse { coarse_factor } else { fine_factor };
    if dir >= 0 {
        current * factor
    } else {
        current / factor
    }
}

/// Apply a resolved normalized Rack modulation onto a working [`RackPatch`].
pub fn apply_rack_modulation(
    rack: &mut RackPatch,
    param: InstrumentParam,
    norm: f32,
    total_frames: usize,
) -> bool {
    rack.write_param_normalized(param, norm, total_frames)
}
