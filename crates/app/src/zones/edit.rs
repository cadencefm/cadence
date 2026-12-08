//! Interactive Rack zone nudging and inline editing.
use super::{format_midi_note, ZoneControl};
use crate::*;
use cadence_core::music::parse_root_midi;
use cadence_core::rack::{module_sample_key, ModuleKind, MAX_CHOKE_GROUPS};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ParsedZoneField {
    Name(String),
    LowMidi(u8),
    HighMidi(u8),
    LowVel(f32),
    HighVel(f32),
    ChokeGroup(Option<u8>),
}

fn parse_midi_token(raw: &str) -> Result<u8> {
    let trimmed = raw.trim();
    if let Ok(midi) = trimmed.parse::<u8>() {
        ensure!(midi <= 127, "MIDI note must be within 0..=127");
        return Ok(midi);
    }
    let midi =
        parse_root_midi(trimmed).context("Expected MIDI note 0..127 or note name such as C2")?;
    ensure!(midi <= 127, "MIDI note must be within 0..=127");
    Ok(midi)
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

impl App {
    /// Open inline command entry (`Enter`) — or Sample Browser on `SamplePath` — for a Rack zone control.
    pub(crate) fn open_zone_control(&mut self, id: Id, field: ZoneControl) -> Result<Outcome> {
        if field == ZoneControl::SamplePath {
            if let Some((zone_id, mod_id)) = self.instrument(id).and_then(|i| {
                let idx = i.rack.clamp_zone_index(self.rack_ui.zone_cursor);
                let z = i.rack.zones.get(idx)?;
                let mid = z
                    .modules
                    .iter()
                    .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
                    .map(|m| m.id);
                Some((z.id, mid))
            }) {
                return self.begin_sample_browser(browser::BrowserTarget::AssignModule {
                    instrument: id,
                    zone_id,
                    module_id: mod_id,
                });
            }
            return Ok(Outcome::default());
        }
        if field.units_hint().is_some() {
            return self.begin_zone_field_value_input(id, field, String::new());
        }
        Ok(Outcome::default())
    }

    /// Parse and validate text input for a structural Rack zone field (SPOT for `ValueInput`).
    pub(crate) fn parse_zone_field_text(
        &self,
        id: Id,
        field: ZoneControl,
        raw: &str,
    ) -> Result<(ParsedZoneField, String)> {
        let trimmed = raw.trim();
        ensure!(self.instrument(id).is_some(), "Instrument missing");
        match field {
            ZoneControl::Name => {
                let clean = crate::drafts::form::validate_printable_name("Zone", trimmed, 32)?;
                Ok((ParsedZoneField::Name(clean.clone()), clean))
            }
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
            ZoneControl::SamplePath => {
                bail!("Control does not accept direct text entry")
            }
        }
    }

    /// Commit a pre-validated `ParsedZoneField` to the active Rack zone.
    pub(crate) fn commit_parsed_zone_field(
        &mut self,
        id: Id,
        parsed: ParsedZoneField,
    ) -> Result<Outcome> {
        let mut rack = self.clone_rack_patch(id)?;
        ensure!(!rack.zones.is_empty(), "Rack has no zones");
        let idx = rack.clamp_zone_index(self.rack_ui.zone_cursor);
        let zone = &mut rack.zones[idx];
        let label = match parsed {
            ParsedZoneField::Name(clean) => {
                zone.name = clean;
                format!("Renamed zone z{} → {}", zone.id, zone.name)
            }
            ParsedZoneField::LowMidi(midi) => {
                zone.set_low_midi(midi);
                format!(
                    "Zone {} MIDI Low → {}",
                    zone.name,
                    format_midi_note(zone.low_midi)
                )
            }
            ParsedZoneField::HighMidi(midi) => {
                zone.set_high_midi(midi);
                format!(
                    "Zone {} MIDI High → {}",
                    zone.name,
                    format_midi_note(zone.high_midi)
                )
            }
            ParsedZoneField::LowVel(vel) => {
                zone.set_low_vel(vel);
                format!("Zone {} Vel Low → {:.0}%", zone.name, zone.low_vel * 100.0)
            }
            ParsedZoneField::HighVel(vel) => {
                zone.set_high_vel(vel);
                format!(
                    "Zone {} Vel High → {:.0}%",
                    zone.name,
                    zone.high_vel * 100.0
                )
            }
            ParsedZoneField::ChokeGroup(group) => {
                zone.set_choke_group(group)?;
                format!(
                    "Zone {} Choke → {}",
                    zone.name,
                    match group {
                        None => "None".into(),
                        Some(g) => format!("Group {g}"),
                    }
                )
            }
        };
        zone.validate()?;
        self.commit(vec![Edit::UpdateRackPatch { id, rack }], label)
    }

    /// Nudge a focused Rack structural zone control in `Mode::Edit` (`h`/`l` fine, `H`/`L` coarse).
    pub(crate) fn nudge_zone_control(
        &mut self,
        id: Id,
        field: ZoneControl,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        if !field.is_adjustable() {
            return Ok(Outcome::default());
        }
        let mut rack = self.clone_rack_patch(id)?;
        if rack.zones.is_empty() {
            return Ok(Outcome::default());
        }
        let idx = rack.clamp_zone_index(self.rack_ui.zone_cursor);
        let zone = &mut rack.zones[idx];
        let label = match field {
            ZoneControl::LowMidi => {
                let step = if coarse { 12 } else { 1 };
                let next =
                    (i16::from(zone.low_midi) + i16::from(direction) * step).clamp(0, 127) as u8;
                zone.set_low_midi(next);
                format!(
                    "Zone {} MIDI Low → {}",
                    zone.name,
                    format_midi_note(zone.low_midi)
                )
            }
            ZoneControl::HighMidi => {
                let step = if coarse { 12 } else { 1 };
                let next =
                    (i16::from(zone.high_midi) + i16::from(direction) * step).clamp(0, 127) as u8;
                zone.set_high_midi(next);
                format!(
                    "Zone {} MIDI High → {}",
                    zone.name,
                    format_midi_note(zone.high_midi)
                )
            }
            ZoneControl::LowVel => {
                let step_pct = if coarse { 5.0 } else { 1.0 };
                let next = (((zone.low_vel * 100.0).round() + f32::from(direction) * step_pct)
                    / 100.0)
                    .clamp(0.0, 1.0);
                zone.set_low_vel(next);
                format!("Zone {} Vel Low → {:.0}%", zone.name, zone.low_vel * 100.0)
            }
            ZoneControl::HighVel => {
                let step_pct = if coarse { 5.0 } else { 1.0 };
                let next = (((zone.high_vel * 100.0).round() + f32::from(direction) * step_pct)
                    / 100.0)
                    .clamp(0.0, 1.0);
                zone.set_high_vel(next);
                format!(
                    "Zone {} Vel High → {:.0}%",
                    zone.name,
                    zone.high_vel * 100.0
                )
            }
            ZoneControl::ChokeGroup => {
                let cur = i16::from(zone.choke_group.unwrap_or(0));
                let slots = i16::from(MAX_CHOKE_GROUPS) + 1;
                let next = (cur + i16::from(direction)).rem_euclid(slots) as u8;
                let group = (next > 0).then_some(next);
                zone.set_choke_group(group)?;
                format!(
                    "Zone {} Choke → {}",
                    zone.name,
                    match group {
                        None => "None".into(),
                        Some(g) => format!("Group {g}"),
                    }
                )
            }
            ZoneControl::Name | ZoneControl::SamplePath => {
                return Ok(Outcome::default());
            }
        };
        self.commit_coalesced(
            vec![Edit::UpdateRackPatch { id, rack }],
            label,
            document::CoalesceKey::Zone {
                instrument: id,
                zone_idx: idx,
                field,
            },
            coalesce,
        )
    }

    /// Audition the currently focused Rack zone at its root MIDI note.
    pub(crate) fn audition_focused_zone(&mut self, id: Id) -> Result<Outcome> {
        let Some((zone_name, midi, zone_id, samplers, has_synth)) =
            self.instrument(id).and_then(|inst| {
                let idx = inst.rack.clamp_zone_index(self.rack_ui.zone_cursor);
                let z = inst.rack.zones.get(idx)?;
                let midi = z.root_midi.clamp(z.low_midi, z.high_midi);
                let samplers: Vec<u16> = z
                    .modules
                    .iter()
                    .filter_map(|m| matches!(m.kind, ModuleKind::Sampler(_)).then_some(m.id))
                    .collect();
                let has_synth = z
                    .modules
                    .iter()
                    .any(|m| matches!(m.kind, ModuleKind::Vco(_) | ModuleKind::Noise(_)));
                Some((z.name.clone(), midi, z.id, samplers, has_synth))
            })
        else {
            return Ok(Outcome::default());
        };
        if !samplers.is_empty() && !has_synth {
            let any_loaded = samplers.iter().any(|&mid| {
                self.assets
                    .samples
                    .contains_key(&module_sample_key(id, zone_id, mid))
            });
            ensure!(
                any_loaded,
                "Zone '{}' sample is unavailable · press Cmd/Ctrl+B to assign a WAV",
                zone_name
            );
        }
        let preset_id = self
            .overlays
            .preset_browser()
            .and_then(|pb| pb.selected_item())
            .map(|item| item.id.clone());
        let label = format!("zone {zone_name} ({})", format_midi_note(midi));
        self.toggle_instrument_preview(id, Some(zone_id), preset_id, midi, 0.85, label)
    }
}
