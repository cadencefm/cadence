//! Song properties and their keyboard and pointer actions.
use super::*;
use cadence_core::material::{EditTiming, MAX_BARS};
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
    cursor: usize,
    scroll_offset: Option<usize>,
    title_buf: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SongPropRowView {
    pub group: &'static str,
    pub label: &'static str,
    pub value: String,
    pub detail: &'static str,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct SongPropertiesView {
    pub rows: Vec<SongPropRowView>,
    pub scroll_offset: Option<usize>,
    pub title_editing: Option<String>,
    pub dirty: bool,
    pub summary: String,
}

impl Playback {
    /// What every lane inherits at `song_step`, for the chrome line: `follows Harmony ·
    /// swing 18%`. `None` when nothing is set there.
    pub(crate) fn song_context_label(&self, song_step: u64) -> Option<String> {
        let project = self.document().project();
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
            self.performance().live_values(),
        );
        if feel > 0.0 {
            parts.push(format!("swing {:.0}%", feel * 100.0));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

impl SongPropertiesState {
    pub(crate) fn new(project: &Project, initial: SongPropRow, edit: bool) -> Self {
        Self {
            cursor: initial.index(),
            scroll_offset: None,
            title_buf: (edit && initial == SongPropRow::Title).then(|| project.title.to_string()),
        }
    }

    pub(crate) fn editing_title(&self) -> bool {
        self.title_buf.is_some()
    }
    pub(crate) fn row(&self) -> SongPropRow {
        SongPropRow::from_index(self.cursor)
    }
    pub(crate) fn select(&mut self, row: usize) -> bool {
        if row >= SongPropRow::ALL.len() || self.editing_title() {
            return false;
        }
        self.cursor = row;
        true
    }
    pub(crate) fn follow_cursor(&mut self) {
        self.scroll_offset = None;
    }
    pub(crate) fn scroll(&mut self, delta: isize) {
        self.scroll_offset = Some(
            self.scroll_offset
                .unwrap_or(self.cursor)
                .saturating_add_signed(delta)
                .min(SongPropRow::ALL.len() - 1),
        );
    }

    pub(crate) fn view(&self, doc: &Document) -> SongPropertiesView {
        let p = doc.project();
        let rows = SongPropRow::ALL
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (label, value, detail) = match row {
                    SongPropRow::Title => (
                        "Title",
                        p.title.to_string(),
                        "Song title shown in chrome and saved project metadata (Click to edit)",
                    ),
                    SongPropRow::Tempo => (
                        "Tempo (BPM)",
                        format!("{:.1} BPM", p.bpm.as_f64()),
                        "Song tempo (20–300 BPM · Click for exact · ←/→ ±1)",
                    ),
                    SongPropRow::TimeSignature => (
                        "Time Signature",
                        format!(
                            "{} ({} steps/bar)",
                            p.time_signature,
                            p.time_signature.steps_per_bar()
                        ),
                        "Default song meter (Click for N/D · ←/→ presets · section overrides)",
                    ),
                    SongPropRow::KeyRoot => (
                        "Key Root",
                        format!(
                            "{} (MIDI {})",
                            note_name_in_key(p.root_midi, key_prefers_flats(p.root_midi, &p.scale)),
                            p.root_midi
                        ),
                        "Tonic pitch class & octave (Click for exact · ←/→ ±1 st)",
                    ),
                    SongPropRow::Scale => (
                        "Scale",
                        scale_label(&p.scale).to_string(),
                        "Musical scale across 13 named scales (Click to cycle)",
                    ),
                    SongPropRow::Harmony => (
                        "Harmony",
                        p.harmony
                            .and_then(|id| p.node(id))
                            .map_or_else(|| "none".into(), |node| node.display_name()),
                        "Default degree curve for all lanes unless overridden (Click to cycle)",
                    ),
                    SongPropRow::Feel => (
                        "Feel",
                        p.feel.map_or_else(
                            || "straight".into(),
                            |amount| format!("swing {:.0}%", amount * 100.0),
                        ),
                        "Default swing for all lanes (0–45% · Click or ←/→ ±1%)",
                    ),
                    SongPropRow::Bars => (
                        "Length (Bars)",
                        format!("{} bars ({} steps)", p.bars.get(), p.arrangement_steps()),
                        "Arrangement length (Click for exact · ←/→ ±1 bar)",
                    ),
                    SongPropRow::EndRule => (
                        "End Rule",
                        match p.end {
                            EndRule::Loop => "Loop".into(),
                            EndRule::Stop => "Stop".into(),
                            EndRule::Continue => "Continue".into(),
                        },
                        "Behavior at the end of the song arrangement (Click to cycle)",
                    ),
                    SongPropRow::LaunchQuantize => (
                        "Launch Quantize",
                        p.timing.launch.label(p),
                        "Boundary for live launches & cues (Click to cycle)",
                    ),
                    SongPropRow::EditTiming => (
                        "Edit Timing",
                        match p.timing.edits {
                            EditTiming::Now => "Immediate (next step)".into(),
                            EditTiming::Launch => "Follow Launch Quantize".into(),
                        },
                        "When live song edits land during playback (Click to toggle)",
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
                    ),
                };
                SongPropRowView {
                    group: row.group(),
                    label,
                    value,
                    detail,
                    selected: i == self.cursor,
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
        SongPropertiesView {
            rows,
            scroll_offset: self.scroll_offset,
            title_editing: self.title_buf.clone(),
            dirty: doc.dirty(),
            summary,
        }
    }

    pub(in crate::controller::editor) fn handle_key(
        &mut self,
        playback: &Playback,
        fields: &value_editor::Fields<'_>,
        key: KeyEvent,
    ) -> Result<Reply> {
        use commands::PropertyVerb;
        let repeat = key.kind == KeyEventKind::Repeat;
        if let Some(buf) = self.title_buf.as_mut() {
            const LIMIT: usize = cadence_core::material::MAX_NAME_LEN;
            match key.code {
                commands::dialog::CANCEL => {
                    self.title_buf = None;
                    return Ok(Reply::Message("Song rename cancelled".into()));
                }
                commands::dialog::ACCEPT if !repeat => {
                    let name = match drafts::form::validate_printable_name("Song title", buf, LIMIT)
                    {
                        Ok(name) => name,
                        Err(error) => return Ok(Reply::Message(format!("{error:#}"))),
                    };
                    self.title_buf = None;
                    return Ok(Reply::command(Action::SetTitle { title: name }));
                }
                commands::CLEAR_TEXT if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buf.clear()
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && buf.chars().count() < LIMIT =>
                {
                    buf.push(c)
                }
                _ => {}
            }
            return Ok(Reply::Done);
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Reply::Done);
        }
        if key.code == commands::dialog::CANCEL {
            return Ok(Reply::Dismiss);
        }
        let Some(binding) =
            commands::resolve_property_binding(commands::OverlaySubMode::Browse, key.code)
        else {
            return Ok(Reply::Done);
        };
        if repeat && !binding.repeatable {
            return Ok(Reply::Done);
        }
        match binding.verb {
            PropertyVerb::Navigate(movement) => {
                PropertySheet::move_cursor(
                    &mut self.cursor,
                    &SongPropRow::ALL.map(SongPropRow::group),
                    movement,
                );
                Ok(Reply::Done)
            }
            PropertyVerb::PickCycleBoundary if self.row() == SongPropRow::LaunchQuantize => Ok(
                Reply::command(StudioCommand::Transport(TransportCommand::OpenCyclePicker)),
            ),
            PropertyVerb::PickCycleBoundary => Ok(Reply::Done),
            PropertyVerb::ActivateRow => self.activate(playback.document().project(), fields),
            PropertyVerb::Adjust(direction) => Ok(self.row().nudge(
                playback.document().project(),
                direction,
                key.modifiers.contains(KeyModifiers::SHIFT),
                repeat,
            )),
            PropertyVerb::ResetRow => Ok(self.row().reset(playback.document().project())),
        }
    }

    pub(in crate::controller::editor) fn activate(
        &mut self,
        project: &Project,
        fields: &value_editor::Fields<'_>,
    ) -> Result<Reply> {
        match self.row() {
            SongPropRow::Title => {
                self.title_buf = Some(project.title.to_string());
                Ok(Reply::Message("Rename Song".into()))
            }
            SongPropRow::Tempo => Ok(Reply::OpenParameter(ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            })),
            SongPropRow::TimeSignature => {
                fields.begin_song_time_signature_value_input(String::new())
            }
            SongPropRow::KeyRoot => fields.begin_song_key_root_value_input(String::new()),
            SongPropRow::Bars => fields.begin_song_bars_value_input(String::new()),
            SongPropRow::LateTolerance => fields.begin_late_tolerance_value_input(String::new()),
            row => Ok(row.nudge(project, 1, false, false)),
        }
    }
}

pub(in crate::controller) enum SongChange {
    Meter(cadence_core::music::TimeSignature),
    Key(u8, Vec<i8>),
    Bars(u32),
}

impl SongPropRow {
    pub(crate) fn parameter(self) -> Option<ParamRef> {
        let slot = match self {
            Self::Tempo => ConductorSlotParam::Tempo,
            Self::Feel => ConductorSlotParam::Feel,
            _ => return None,
        };
        Some(ParamRef::Song { slot })
    }

    fn nudge(self, p: &Project, direction: i8, coarse: bool, repeat: bool) -> Reply {
        let steps = if coarse { 3 } else { 1 };
        let change = match self {
            Self::Title => return Reply::Done,
            Self::Tempo | Self::Feel => {
                return self.parameter().map_or(Reply::Done, |address| {
                    Reply::command(HandGesture::Nudge {
                        address,
                        direction,
                        coarse,
                        repeat,
                    })
                })
            }
            Self::TimeSignature => {
                let meter = (0..steps).fold(p.time_signature, |ts, _| ts.cycle(direction));
                SongChange::Meter(meter)
            }
            Self::KeyRoot => {
                let delta = i16::from(direction) * if coarse { 12 } else { 1 };
                SongChange::Key(
                    (i16::from(p.root_midi) + delta).clamp(0, 127) as u8,
                    p.scale.clone(),
                )
            }
            Self::Scale => {
                let scale = (0..steps).fold(p.scale.as_slice(), |scale, _| {
                    cycle_scale(scale, direction).intervals
                });
                SongChange::Key(p.root_midi, scale.to_vec())
            }
            Self::Harmony => {
                let choices = std::iter::once(None)
                    .chain(
                        p.nodes
                            .iter()
                            .filter(|node| {
                                p.node_type(node.id).ok()
                                    == Some(NodeType::Values(ValueUnit::Degrees))
                            })
                            .map(|node| Some(node.id)),
                    )
                    .collect::<Vec<_>>();
                let at = choices
                    .iter()
                    .position(|v| *v == p.harmony)
                    .unwrap_or_default();
                let next = (at as isize + isize::from(direction)).rem_euclid(choices.len() as isize)
                    as usize;
                return Reply::command(Action::SetSongHarmony {
                    node: choices[next],
                });
            }
            Self::Bars => {
                let delta = isize::from(direction) * if coarse { 8 } else { 1 };
                SongChange::Bars(p.bars.get().saturating_add_signed(delta).clamp(1, MAX_BARS) as u32)
            }
            Self::EndRule => {
                return Reply::command(Action::SetEndRule {
                    rule: p.end.cycle(direction.into()),
                })
            }
            Self::LaunchQuantize => {
                return Reply::Timing(TimingChange::Nudge(
                    TimingField::Launch,
                    direction.into(),
                    repeat,
                ))
            }
            Self::EditTiming => {
                return Reply::Timing(TimingChange::Nudge(
                    TimingField::Edits,
                    direction.into(),
                    false,
                ))
            }
            Self::LateTolerance => {
                return Reply::Timing(TimingChange::Nudge(
                    TimingField::Tolerance,
                    direction.into(),
                    repeat,
                ))
            }
        };
        Reply::Select(SelectionEdit::Song { change, repeat })
    }

    pub(in crate::controller::editor) fn reset(self, p: &Project) -> Reply {
        let defaults = Project::default();
        match self {
            Self::Title => Reply::Done,
            Self::Tempo | Self::Feel => self
                .parameter()
                .map_or(Reply::Done, |a| Reply::command(HandGesture::Reset(a))),
            Self::TimeSignature => Reply::command(Action::SetTimeSignature {
                time_signature: defaults.time_signature,
            }),
            Self::KeyRoot => Reply::command(Action::SetKey {
                root_midi: defaults.root_midi,
                scale: p.scale.clone(),
            }),
            Self::Scale => Reply::command(Action::SetKey {
                root_midi: p.root_midi,
                scale: defaults.scale,
            }),
            Self::Harmony => Reply::command(Action::SetSongHarmony { node: None }),
            Self::Bars => Reply::command(Action::SetBars {
                bars: defaults.bars.get() as u32,
            }),
            Self::EndRule => Reply::command(Action::SetEndRule { rule: defaults.end }),
            Self::LaunchQuantize => Reply::Timing(TimingChange::Reset(TimingField::Launch)),
            Self::EditTiming => Reply::Timing(TimingChange::Reset(TimingField::Edits)),
            Self::LateTolerance => Reply::Timing(TimingChange::Reset(TimingField::Tolerance)),
        }
    }
}
