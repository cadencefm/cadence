//! Interactive Rack zone nudging and inline editing.
use super::{format_midi_note, ZoneControl};
use crate::*;
use cadence_core::params::parse_midi_note;
use cadence_core::rack::MAX_CHOKE_GROUPS;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ParsedZoneField {
    LowMidi(u8),
    HighMidi(u8),
    LowVel(f32),
    HighVel(f32),
    ChokeGroup(Option<u8>),
}

fn parse_midi_token(raw: &str) -> Result<u8> {
    parse_midi_note(raw)
}

fn parse_velocity_token(raw: &str) -> Result<f32> {
    param_ops::parse_percent(raw)
}

fn parse_choke_token(raw: &str) -> Result<Option<u8>> {
    let lower = raw.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "none" | "off" | "0" | "-") {
        return Ok(None);
    }
    let digits = lower
        .strip_prefix("group")
        .or_else(|| lower.strip_prefix('c'))
        .unwrap_or(&lower)
        .trim();
    let group: u8 = digits
        .parse()
        .with_context(|| format!("Choke group must be none or 1..={MAX_CHOKE_GROUPS}"))?;
    ensure!(
        (1..=MAX_CHOKE_GROUPS).contains(&group),
        "Choke group must be none or 1..={MAX_CHOKE_GROUPS}"
    );
    Ok(Some(group))
}

impl ZoneControl {
    /// Parse and validate text input for a structural Rack zone field (SPOT for `ValueInput`).
    pub(crate) fn parse(self, raw: &str) -> Result<(ParsedZoneField, String)> {
        let trimmed = raw.trim();
        let field = self;
        match field {
            ZoneControl::LowMidi => {
                let midi = parse_midi_token(trimmed)?;
                Ok((ParsedZoneField::LowMidi(midi), format_midi_note(midi)))
            }
            ZoneControl::HighMidi => {
                let midi = parse_midi_token(trimmed)?;
                Ok((ParsedZoneField::HighMidi(midi), format_midi_note(midi)))
            }
            ZoneControl::LowVel => {
                let vel = parse_velocity_token(trimmed)?;
                Ok((ParsedZoneField::LowVel(vel), format!("{:.0}%", vel * 100.0)))
            }
            ZoneControl::HighVel => {
                let vel = parse_velocity_token(trimmed)?;
                Ok((
                    ParsedZoneField::HighVel(vel),
                    format!("{:.0}%", vel * 100.0),
                ))
            }
            ZoneControl::ChokeGroup => {
                let group = parse_choke_token(trimmed)?;
                let preview = match group {
                    None => "None".into(),
                    Some(g) => format!("Group {g}"),
                };
                Ok((ParsedZoneField::ChokeGroup(group), preview))
            }
            ZoneControl::Name | ZoneControl::SamplePath => {
                bail!("Control does not accept direct text entry")
            }
        }
    }
}

impl ZoneControl {
    pub(crate) fn adjustment(
        self,
        zone: &RackZone,
        edit: crate::controls::Adjustment,
    ) -> Option<ParsedZoneField> {
        use crate::controls::Adjustment;
        use ParsedZoneField as Value;
        let (direction, coarse) = match edit {
            Adjustment::Reset => {
                return match self {
                    Self::LowMidi => Some(Value::LowMidi(0)),
                    Self::HighMidi => Some(Value::HighMidi(127)),
                    Self::LowVel => Some(Value::LowVel(0.0)),
                    Self::HighVel => Some(Value::HighVel(1.0)),
                    Self::ChokeGroup => Some(Value::ChokeGroup(None)),
                    Self::Name | Self::SamplePath => None,
                }
            }
            Adjustment::Nudge {
                direction, coarse, ..
            } => (direction, coarse),
        };
        let midi = |current| {
            (i16::from(current) + i16::from(direction) * if coarse { 12 } else { 1 }).clamp(0, 127)
                as u8
        };
        let velocity = |value: f32| {
            (((value * 100.).round() + f32::from(direction) * if coarse { 5.0 } else { 1.0 })
                / 100.)
                .clamp(0., 1.)
        };
        Some(match self {
            Self::LowMidi => Value::LowMidi(midi(zone.low_midi())),
            Self::HighMidi => Value::HighMidi(midi(zone.high_midi())),
            Self::LowVel => Value::LowVel(velocity(zone.low_vel())),
            Self::HighVel => Value::HighVel(velocity(zone.high_vel())),
            Self::ChokeGroup => {
                let slots = i16::from(MAX_CHOKE_GROUPS) + 1;
                let next = (i16::from(zone.choke_group().unwrap_or(0)) + i16::from(direction))
                    .rem_euclid(slots) as u8;
                Value::ChokeGroup((next != 0).then_some(next))
            }
            Self::Name | Self::SamplePath => return None,
        })
    }
}

impl ParsedZoneField {
    pub(crate) fn field(&self) -> ZoneControl {
        match self {
            Self::LowMidi(_) => ZoneControl::LowMidi,
            Self::HighMidi(_) => ZoneControl::HighMidi,
            Self::LowVel(_) => ZoneControl::LowVel,
            Self::HighVel(_) => ZoneControl::HighVel,
            Self::ChokeGroup(_) => ZoneControl::ChokeGroup,
        }
    }

    pub(crate) fn write(self, zone: &mut RackZone) -> Result<String> {
        let label = match self {
            ParsedZoneField::LowMidi(midi) => {
                zone.set_low_midi(midi);
                format!(
                    "Zone {} MIDI Low → {}",
                    zone.name(),
                    format_midi_note(zone.low_midi())
                )
            }
            ParsedZoneField::HighMidi(midi) => {
                zone.set_high_midi(midi);
                format!(
                    "Zone {} MIDI High → {}",
                    zone.name(),
                    format_midi_note(zone.high_midi())
                )
            }
            ParsedZoneField::LowVel(vel) => {
                zone.set_low_vel(vel);
                format!(
                    "Zone {} Vel Low → {:.0}%",
                    zone.name(),
                    zone.low_vel() * 100.0
                )
            }
            ParsedZoneField::HighVel(vel) => {
                zone.set_high_vel(vel);
                format!(
                    "Zone {} Vel High → {:.0}%",
                    zone.name(),
                    zone.high_vel() * 100.0
                )
            }
            ParsedZoneField::ChokeGroup(group) => {
                zone.set_choke_group(group)?;
                format!(
                    "Zone {} Choke → {}",
                    zone.name(),
                    match group {
                        None => "None".into(),
                        Some(g) => format!("Group {g}"),
                    }
                )
            }
        };
        zone.validate()?;
        Ok(label)
    }
}
