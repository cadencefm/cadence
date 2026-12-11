//! Song / Project Properties modal (`Cmd/Ctrl+I` and Action Palette):
//! Title, Tempo (BPM), Key Root, Scale (13-scale `cadence_core::music::NAMED_SCALES` SPOT),
//! the harmony and feel every lane inherits, Length (Bars), End Rule, and Project Live
//! Timing — all landing cleanly on the `u` undo stack.
use super::*;
use cadence_core::material::{EditTiming, MAX_BARS, MAX_LATE_TOLERANCE};
use cadence_core::music::{cycle_scale, key_prefers_flats, note_name_in_key, scale_label, EndRule};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongPropRow {
    Title,
    Tempo,
    TimeSignature,
    KeyRoot,
    Scale,
    Harmony,
    Feel,
    Bars,
    EndRule,
    LaunchQuantize,
    EditTiming,
    LateTolerance,
}

impl SongPropRow {
    pub(crate) const ALL: [Self; 12] = [
        Self::Title,
        Self::Tempo,
        Self::TimeSignature,
        Self::KeyRoot,
        Self::Scale,
        Self::Harmony,
        Self::Feel,
        Self::Bars,
        Self::EndRule,
        Self::LaunchQuantize,
        Self::EditTiming,
        Self::LateTolerance,
    ];

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|&r| r == self).unwrap_or(0)
    }

    pub(crate) fn from_index(index: usize) -> Self {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }

    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Title | Self::Tempo | Self::TimeSignature => "PROJECT",
            Self::KeyRoot | Self::Scale => "MUSICAL KEY",
            Self::Harmony | Self::Feel => "EVERY LANE",
            Self::Bars | Self::EndRule => "ARRANGEMENT",
            Self::LaunchQuantize | Self::EditTiming | Self::LateTolerance => "LIVE TIMING",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SongPropertiesState {
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub title_buf: Option<String>,
    pub editing_values: bool,
}

#[derive(Clone, Debug)]
pub struct SongPropRowView {
    pub group: &'static str,
    pub label: &'static str,
    pub value: String,
    pub detail: &'static str,
    pub selected: bool,
    pub adjustable: bool,
}

#[derive(Clone, Debug)]
pub struct SongPropertiesView {
    pub rows: Vec<SongPropRowView>,
    pub scroll_offset: Option<usize>,
    pub title_editing: Option<String>,
    pub dirty: bool,
    pub summary: String,
}

impl App {
    pub(crate) fn open_song_properties(&mut self, initial_row: SongPropRow, edit_title: bool) {
        let mut state = SongPropertiesState {
            cursor: initial_row.index(),
            scroll_offset: None,
            title_buf: None,
            editing_values: false,
        };
        if edit_title && initial_row == SongPropRow::Title {
            state.title_buf = Some(self.doc.project().title.to_string());
            self.status = "Rename Song · Enter saves · Ctrl+u clear · Esc cancels".into();
        } else {
            self.status =
                "Song Properties · Click to cycle / edit · ←/→ adjust · Alt-Click or 0 reset · Esc close"
                    .into();
        }
        self.open_sheet_overlay(crate::state::ActiveOverlay::SongProperties(state));
    }

    /// What every lane inherits at `song_step`, for the chrome line: `follows Harmony ·
    /// swing 18%`. `None` when nothing is set there.
    pub(crate) fn song_context_label(&self, song_step: u64) -> Option<String> {
        let project = self.doc.project();
        let mut parts = Vec::new();
        // The harmony at the playhead: a section or instance may set its own.
        if let Some(harmony) = project
            .harmony_at(song_step)
            .and_then(|(id, _)| project.node(id))
        {
            parts.push(format!("follows {}", harmony.display_name()));
        }
        let feel = project.conductor_feel_at(
            song_step,
            project.conductor_at(song_step),
            self.session.perf.live_values(),
        );
        if feel > 0.0 {
            parts.push(format!("swing {:.0}%", feel * 100.0));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// The degree curves the song can follow, in project order.
    pub(crate) fn harmony_candidates(&self) -> Vec<Id> {
        let project = self.doc.project();
        project
            .nodes
            .iter()
            .filter(|node| {
                project.node_type(node.id).ok()
                    == Some(NodeType::Values(cadence_core::material::ValueUnit::Degrees))
            })
            .map(|node| node.id)
            .collect()
    }

    /// Set or clear the harmony every lane follows.
    pub(crate) fn set_song_harmony(&mut self, node: Option<Id>) -> Result<Outcome> {
        let label = match node.and_then(|id| self.node(id)) {
            Some(curve) => format!("Every lane follows {}", curve.display_name()),
            None => "No song harmony".into(),
        };
        self.commit(vec![Edit::SetHarmony { node }], label)
    }

    /// Set or clear the feel every lane plays with. Zero is straight.
    pub(crate) fn set_song_feel(&mut self, amount: Option<f32>, coalesce: bool) -> Result<Outcome> {
        let amount = amount.filter(|swing| *swing > 0.0);
        let label = match amount {
            Some(swing) => format!("Every lane swings {:.0}%", swing * 100.0),
            None => "Song feel is straight".into(),
        };
        self.commit_coalesced(
            vec![Edit::SetFeel { amount }],
            label,
            document::CoalesceKey::SongFeel,
            coalesce,
        )
    }

    pub fn song_properties_view(&self) -> Option<SongPropertiesView> {
        let state = self.overlays.song_props()?;
        let p = self.doc.project();
        let rows = SongPropRow::ALL
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (label, value, detail, adjustable) = match row {
                    SongPropRow::Title => (
                        "Title",
                        p.title.to_string(),
                        "Song title shown in chrome and saved project metadata (Click to edit)",
                        false,
                    ),
                    SongPropRow::Tempo => (
                        "Tempo (BPM)",
                        format!("{:.1} BPM", p.bpm.as_f64()),
                        "Song tempo (20–300 BPM · Click for exact · ←/→ ±1)",
                        true,
                    ),
                    SongPropRow::TimeSignature => (
                        "Time Signature",
                        format!(
                            "{} ({} steps/bar)",
                            p.time_signature,
                            p.time_signature.steps_per_bar()
                        ),
                        "Default song meter (Click for N/D · ←/→ presets · section overrides)",
                        true,
                    ),
                    SongPropRow::KeyRoot => (
                        "Key Root",
                        format!(
                            "{} (MIDI {})",
                            note_name_in_key(p.root_midi, key_prefers_flats(p.root_midi, &p.scale)),
                            p.root_midi
                        ),
                        "Tonic pitch class & octave (Click for exact · ←/→ ±1 st)",
                        true,
                    ),
                    SongPropRow::Scale => (
                        "Scale",
                        scale_label(&p.scale).to_string(),
                        "Musical scale across 13 named scales (Click to cycle)",
                        true,
                    ),
                    SongPropRow::Harmony => (
                        "Harmony",
                        p.harmony
                            .and_then(|id| p.node(id))
                            .map_or_else(|| "none".into(), |node| node.display_name()),
                        "Default degree curve for all lanes unless overridden (Click to cycle)",
                        true,
                    ),
                    SongPropRow::Feel => (
                        "Feel",
                        p.feel.map_or_else(
                            || "straight".into(),
                            |amount| format!("swing {:.0}%", amount * 100.0),
                        ),
                        "Default swing for all lanes (0–45% · Click or ←/→ ±1%)",
                        true,
                    ),
                    SongPropRow::Bars => (
                        "Length (Bars)",
                        format!("{} bars ({} steps)", p.bars.get(), p.arrangement_steps()),
                        "Arrangement length (Click for exact · ←/→ ±1 bar)",
                        true,
                    ),
                    SongPropRow::EndRule => (
                        "End Rule",
                        match p.end {
                            EndRule::Loop => "Loop".into(),
                            EndRule::Stop => "Stop".into(),
                            EndRule::Continue => "Continue".into(),
                        },
                        "Behavior at the end of the song arrangement (Click to cycle)",
                        true,
                    ),
                    SongPropRow::LaunchQuantize => (
                        "Launch Quantize",
                        p.timing.launch.label(p),
                        "Boundary for live launches & cues (Click to cycle · c pick Cycle)",
                        true,
                    ),
                    SongPropRow::EditTiming => (
                        "Edit Timing",
                        match p.timing.edits {
                            EditTiming::Now => "Immediate (next step)".into(),
                            EditTiming::Launch => "Follow Launch Quantize".into(),
                        },
                        "When live song edits land during playback (Click to toggle)",
                        true,
                    ),
                    SongPropRow::LateTolerance => (
                        "Late Tolerance",
                        format!(
                            "{} step{}",
                            p.timing.late_tolerance_steps,
                            if p.timing.late_tolerance_steps == 1 {
                                ""
                            } else {
                                "s"
                            }
                        ),
                        "Grace window (0–4 steps) after a boundary · Click for exact",
                        true,
                    ),
                };
                SongPropRowView {
                    group: row.group(),
                    label,
                    value,
                    detail,
                    selected: i == state.cursor,
                    adjustable,
                }
            })
            .collect();
        let summary = format!(
            "{}  ·  {:.1} BPM  ·  {}  ·  {} {}  ·  {} bars",
            p.title,
            p.bpm.as_f64(),
            p.time_signature,
            note_name_in_key(p.root_midi, key_prefers_flats(p.root_midi, &p.scale)),
            scale_label(&p.scale),
            p.bars.get()
        );
        Some(SongPropertiesView {
            rows,
            scroll_offset: state.scroll_offset,
            title_editing: state.title_buf.clone(),
            dirty: self.dirty(),
            summary,
        })
    }

    fn adjust_song_property(
        &mut self,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        let row = SongPropRow::from_index(self.overlays.song_props().map_or(0, |sp| sp.cursor));
        let p = self.doc.project();
        match row {
            SongPropRow::Title => Ok(Outcome::default()),
            SongPropRow::Tempo => self.nudge_param(
                ParamRef::Song {
                    slot: ConductorSlotParam::Tempo,
                },
                direction,
                coarse,
                coalesce,
            ),
            SongPropRow::TimeSignature => {
                let steps = if coarse { 3 } else { 1 };
                let mut ts = p.time_signature;
                for _ in 0..steps {
                    ts = ts.cycle(direction);
                }
                let edits = self.song_time_signature_edits(ts);
                self.commit_coalesced(
                    edits,
                    format!("Time signature → {ts}"),
                    document::CoalesceKey::SongTimeSignature,
                    coalesce,
                )
            }
            SongPropRow::KeyRoot => {
                let delta = i16::from(direction) * if coarse { 12 } else { 1 };
                let root_midi = (i16::from(p.root_midi) + delta).clamp(0, 127) as u8;
                let scale = p.scale.clone();
                let label = format!(
                    "Key → {} {}",
                    note_name_in_key(root_midi, key_prefers_flats(root_midi, &scale)),
                    scale_label(&scale)
                );
                self.commit_coalesced(
                    vec![Edit::SetKey { root_midi, scale }],
                    label,
                    document::CoalesceKey::SongKey,
                    coalesce,
                )
            }
            SongPropRow::Scale => {
                let steps = if coarse { 3 } else { 1 };
                let mut current = p.scale.as_slice();
                let mut spec = cycle_scale(current, direction);
                for _ in 1..steps {
                    current = spec.intervals;
                    spec = cycle_scale(current, direction);
                }
                let root_midi = p.root_midi;
                let label = format!(
                    "Key → {} {}",
                    note_name_in_key(root_midi, key_prefers_flats(root_midi, spec.intervals)),
                    spec.label
                );
                self.commit_coalesced(
                    vec![Edit::SetKey {
                        root_midi,
                        scale: spec.intervals.to_vec(),
                    }],
                    label,
                    document::CoalesceKey::SongKey,
                    coalesce,
                )
            }
            SongPropRow::Harmony => {
                // Cycle through "none" and every degree curve in the project.
                let mut choices: Vec<Option<Id>> = vec![None];
                choices.extend(self.harmony_candidates().into_iter().map(Some));
                let at = choices
                    .iter()
                    .position(|choice| *choice == p.harmony)
                    .unwrap_or(0) as isize;
                let next = (at + isize::from(direction)).rem_euclid(choices.len() as isize);
                self.set_song_harmony(choices[next as usize])
            }
            SongPropRow::Feel => self.nudge_param(
                ParamRef::Song {
                    slot: ConductorSlotParam::Feel,
                },
                direction,
                coarse,
                coalesce,
            ),
            SongPropRow::Bars => {
                let delta = isize::from(direction) * if coarse { 8 } else { 1 };
                let bars = (p.bars.get() as isize + delta).clamp(1, MAX_BARS as isize) as usize;
                self.commit_coalesced(
                    vec![Edit::SetBars { bars }],
                    format!("Arrangement length → {bars} bars"),
                    document::CoalesceKey::SongBars,
                    coalesce,
                )
            }
            SongPropRow::EndRule => {
                let next = if direction >= 0 {
                    p.end.next()
                } else {
                    match p.end {
                        EndRule::Loop => EndRule::Continue,
                        EndRule::Stop => EndRule::Loop,
                        EndRule::Continue => EndRule::Stop,
                    }
                };
                self.set_end_rule(next)
            }
            SongPropRow::LaunchQuantize => {
                let choices = self.live_boundary_choices();
                let current = p.timing.launch;
                let idx = choices.iter().position(|&b| b == current).unwrap_or(0) as isize;
                let next = choices
                    [(idx + isize::from(direction)).rem_euclid(choices.len() as isize) as usize];
                let mut timing = p.timing;
                timing.launch = next;
                let label = format!("Launch quantize → {}", next.label(p));
                self.commit_coalesced(
                    vec![Edit::SetLiveTiming { timing }],
                    label,
                    document::CoalesceKey::SongTiming,
                    coalesce,
                )
            }
            SongPropRow::EditTiming => self.toggle_edit_timing(),
            SongPropRow::LateTolerance => {
                let mut timing = p.timing;
                let max = MAX_LATE_TOLERANCE as isize;
                let next = (timing.late_tolerance_steps as isize + isize::from(direction))
                    .clamp(0, max) as u32;
                timing.late_tolerance_steps = next;
                let label = format!(
                    "Late boundary tolerance → {next} step{}",
                    if next == 1 { "" } else { "s" }
                );
                self.commit_coalesced(
                    vec![Edit::SetLiveTiming { timing }],
                    label,
                    document::CoalesceKey::SongTiming,
                    coalesce,
                )
            }
        }
    }

    pub(crate) fn reset_song_property(&mut self) -> Result<Outcome> {
        let row = SongPropRow::from_index(self.overlays.song_props().map_or(0, |sp| sp.cursor));
        let defaults = Project::default();
        let p = self.doc.project();
        match row {
            SongPropRow::Title => Ok(Outcome::default()),
            SongPropRow::Tempo => self.reset_param_default(ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            }),
            SongPropRow::TimeSignature => {
                let edits = self.song_time_signature_edits(defaults.time_signature);
                self.commit(
                    edits,
                    format!("Reset Time Signature → {}", defaults.time_signature),
                )
            }
            SongPropRow::KeyRoot => {
                let scale = p.scale.clone();
                let label = format!(
                    "Reset Key Root → {} {}",
                    note_name_in_key(
                        defaults.root_midi,
                        key_prefers_flats(defaults.root_midi, &scale)
                    ),
                    scale_label(&scale)
                );
                self.commit(
                    vec![Edit::SetKey {
                        root_midi: defaults.root_midi,
                        scale,
                    }],
                    label,
                )
            }
            SongPropRow::Scale => {
                let root_midi = p.root_midi;
                let label = format!(
                    "Reset Scale → {} {}",
                    note_name_in_key(root_midi, key_prefers_flats(root_midi, &defaults.scale)),
                    scale_label(&defaults.scale)
                );
                self.commit(
                    vec![Edit::SetKey {
                        root_midi,
                        scale: defaults.scale,
                    }],
                    label,
                )
            }
            SongPropRow::Harmony => self.set_song_harmony(None),
            SongPropRow::Feel => {
                let addr = ParamRef::Song {
                    slot: ConductorSlotParam::Feel,
                };
                if self.session.perf.live_value(addr).is_some() {
                    let name = self.param_label(addr);
                    if let Some(released) = self.release_live_value(addr, &name)? {
                        return Ok(released);
                    }
                }
                self.set_song_feel(None, false)
            }
            SongPropRow::Bars => self.commit(
                vec![Edit::SetBars {
                    bars: defaults.bars.get(),
                }],
                format!("Reset Arrangement length → {} bars", defaults.bars.get()),
            ),
            SongPropRow::EndRule => self.set_end_rule(defaults.end),
            SongPropRow::LaunchQuantize => {
                let mut timing = p.timing;
                timing.launch = defaults.timing.launch;
                let label = format!("Reset Launch quantize → {}", timing.launch.label(p));
                self.commit(vec![Edit::SetLiveTiming { timing }], label)
            }
            SongPropRow::EditTiming => {
                let mut timing = p.timing;
                timing.edits = defaults.timing.edits;
                self.commit(
                    vec![Edit::SetLiveTiming { timing }],
                    "Reset Edit timing → default".into(),
                )
            }
            SongPropRow::LateTolerance => {
                let mut timing = p.timing;
                timing.late_tolerance_steps = defaults.timing.late_tolerance_steps;
                self.commit(
                    vec![Edit::SetLiveTiming { timing }],
                    format!(
                        "Reset Late tolerance → {} steps",
                        timing.late_tolerance_steps
                    ),
                )
            }
        }
    }

    pub(super) fn handle_song_properties(&mut self, key: KeyEvent) -> Result<Outcome> {
        let repeat = key.kind == KeyEventKind::Repeat;
        if let Some(mut buf) = self
            .overlays
            .song_props_mut()
            .and_then(|sp| sp.title_buf.take())
        {
            match key.code {
                KeyCode::Esc => {
                    self.status = "Song rename cancelled".into();
                    return Ok(Outcome::default());
                }
                KeyCode::Enter if !repeat => {
                    let trimmed =
                        match drafts::form::validate_printable_name("Song title", &buf, 120) {
                            Ok(valid) => valid,
                            Err(err) => {
                                if let Some(sp) = self.overlays.song_props_mut() {
                                    sp.title_buf = Some(buf);
                                }
                                self.status = format!("{err:#}");
                                return Ok(Outcome::default());
                            }
                        };
                    let out = self.commit(
                        vec![Edit::RenameProject {
                            title: trimmed.clone(),
                        }],
                        format!("Renamed song → '{trimmed}'"),
                    )?;
                    return Ok(out);
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buf.clear();
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && buf.chars().count() < 120 =>
                {
                    buf.push(c);
                }
                _ => {}
            }
            if let Some(sp) = self.overlays.song_props_mut() {
                sp.title_buf = Some(buf);
            }
            return Ok(Outcome::default());
        }

        // Unbound Ctrl/Alt chords are ignored (Ctrl+z / Ctrl+Shift+z / Ctrl+r dispatch via CHORD_BINDINGS).
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Outcome::default());
        }

        if key.code == KeyCode::Esc {
            if let Some(sp) = self.overlays.song_props_mut() {
                if sp.editing_values {
                    sp.editing_values = false;
                    self.status = "Song Properties · browse mode".into();
                    return Ok(Outcome::default());
                }
            }
            self.close_modal();
            self.status = "Closed Song Properties".into();
            return Ok(Outcome::default());
        }

        let max_idx = SongPropRow::ALL.len() - 1;
        let groups = SongPropRow::ALL.map(SongPropRow::group);

        let Some((cursor, editing_values)) = self
            .overlays
            .song_props()
            .map(|sp| (sp.cursor, sp.editing_values))
        else {
            return Ok(Outcome::default());
        };
        let active_row = SongPropRow::from_index(cursor);
        let sub_mode = if editing_values {
            crate::commands::OverlaySubMode::Edit
        } else {
            crate::commands::OverlaySubMode::Browse
        };
        let Some(binding) = crate::commands::resolve_song_props_binding(sub_mode, key.code) else {
            return Ok(Outcome::default());
        };
        if repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }

        use crate::commands::SongPropsVerb;
        match binding.verb {
            SongPropsVerb::NextRow => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = (sp.cursor + 1).min(max_idx);
                }
            }
            SongPropsVerb::PrevRow => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = sp.cursor.saturating_sub(1);
                }
            }
            SongPropsVerb::FirstRow => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = 0;
                }
            }
            SongPropsVerb::LastRow => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = max_idx;
                }
            }
            SongPropsVerb::PageUp => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = sp.cursor.saturating_sub(6);
                }
            }
            SongPropsVerb::PageDown => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = (sp.cursor + 6).min(max_idx);
                }
            }
            SongPropsVerb::NextGroup => {
                if let Some(next) = crate::jump_group_index(&groups, cursor, true) {
                    if let Some(sp) = self.overlays.song_props_mut() {
                        sp.cursor = next;
                    }
                }
            }
            SongPropsVerb::PrevGroup => {
                if let Some(next) = crate::jump_group_index(&groups, cursor, false) {
                    if let Some(sp) = self.overlays.song_props_mut() {
                        sp.cursor = next;
                    }
                }
            }
            SongPropsVerb::PickCycleBoundary => {
                if active_row == SongPropRow::LaunchQuantize {
                    return self.open_cycle_boundary_picker();
                }
            }
            SongPropsVerb::ActivateRow => return self.activate_song_property(active_row),
            SongPropsVerb::Adjust { direction, coarse } => {
                let is_coarse = coarse || key.modifiers.contains(KeyModifiers::SHIFT);
                return self.adjust_song_property(direction, is_coarse, repeat);
            }
            SongPropsVerb::ResetRow => return self.reset_song_property(),
        }
        Ok(Outcome::default())
    }

    pub(crate) fn activate_song_property(&mut self, active_row: SongPropRow) -> Result<Outcome> {
        match active_row {
            SongPropRow::Title => {
                let title = self.doc.project().title.to_string();
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.title_buf = Some(title);
                }
                self.status = "Rename Song · Enter saves · Ctrl+u clear · Esc cancels".into();
                Ok(Outcome::default())
            }
            SongPropRow::Tempo => self.begin_song_bpm_value_input(String::new()),
            SongPropRow::TimeSignature => self.begin_song_time_signature_value_input(String::new()),
            SongPropRow::KeyRoot => self.begin_song_key_root_value_input(String::new()),
            SongPropRow::Bars => self.begin_song_bars_value_input(String::new()),
            SongPropRow::LateTolerance => self.begin_late_tolerance_value_input(String::new()),
            _ => self.adjust_song_property(1, false, false),
        }
    }
}
