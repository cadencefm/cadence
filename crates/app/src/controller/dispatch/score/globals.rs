//! Song-global metadata, harmony/feel/tempo/meter, live timing, and entity rename validation.
use crate::document::SongEdit;
use crate::*;
use cadence_core::material::{Boundary, EditTiming, LiveTiming, MAX_LATE_TOLERANCE, MAX_NAME_LEN};

impl Document {
    /// Single authoritative entity-rename validator shared by inline value entry and document planners.
    pub(crate) fn validate_entity_rename(&self, entity: EntityRef, raw: &str) -> Result<String> {
        let project = self.authored_project();
        match entity {
            EntityRef::Rack(RackRef::Rack(id)) => {
                let trimmed = crate::drafts::form::validate_printable_name("Rack", raw, 80)?;
                ensure!(
                    !trimmed.eq_ignore_ascii_case("Master"),
                    "Rack name 'Master' is reserved"
                );
                ensure!(
                    !project
                        .racks
                        .iter()
                        .any(|r| r.id != id && r.name.eq_ignore_ascii_case(&trimmed)),
                    "A Rack named '{trimmed}' already exists"
                );
                Ok(trimmed)
            }
            EntityRef::Lane(id) => {
                let clean =
                    crate::drafts::form::validate_printable_name("Lane", raw, MAX_NAME_LEN)?;
                ensure!(
                    !project
                        .lanes
                        .iter()
                        .any(|l| l.id != id && l.name.eq_ignore_ascii_case(&clean)),
                    "Lane '{clean}' already exists"
                );
                Ok(clean)
            }
            EntityRef::Effect(_) => crate::drafts::form::validate_printable_name("Effect", raw, 80),
            EntityRef::Macro(_) => crate::drafts::form::validate_printable_name(
                "Macro",
                raw,
                cadence_core::macros::MAX_MACRO_NAME_LEN,
            ),
            EntityRef::Section(id) => {
                let trimmed =
                    crate::drafts::form::validate_printable_name("Section", raw, MAX_NAME_LEN)?;
                ensure!(
                    !project
                        .sections
                        .iter()
                        .any(|s| s.id != id && s.name.eq_ignore_ascii_case(&trimmed)),
                    "Section '{trimmed}' exists"
                );
                Ok(trimmed)
            }
            EntityRef::Node(id) => {
                self.plan_node_rename(id, Some(raw))?;
                Ok(raw.trim().to_string())
            }
            EntityRef::Module { .. } | EntityRef::Zone { .. } => {
                crate::drafts::form::validate_printable_name(entity.badge(), raw, 32)
            }
            EntityRef::RackMod { .. } => {
                crate::drafts::form::validate_printable_name("Modulator", raw, 80)
            }
            other => bail!("{} entities cannot be renamed here", other.badge()),
        }
    }

    /// The edit that makes the song long enough to hold `end_step`, if it is not already.
    pub(crate) fn grow_song_to(&self, end_step: u32) -> Vec<Edit> {
        let bars = self
            .authored_project()
            .bar_map()
            .bars_covering(u64::from(end_step));
        if bars > self.authored_project().bars.get() {
            vec![Edit::SetBars { bars }]
        } else {
            Vec::new()
        }
    }

    /// Set or clear the harmony every lane follows.
    pub(in crate::controller::dispatch) fn set_song_harmony(
        &self,
        node: Option<Id>,
    ) -> Result<SongEdit> {
        let label = match node.and_then(|id| self.authored_project().node(id)) {
            Some(curve) => format!("Every lane follows {}", curve.display_name()),
            None => "No song harmony".into(),
        };
        Ok(SongEdit::new(vec![Edit::SetHarmony { node }], label))
    }

    /// Set or clear the feel every lane plays with. Zero is straight.
    pub(in crate::controller::dispatch) fn set_song_feel(
        &self,
        amount: Option<f32>,
        coalesce: bool,
    ) -> Result<SongEdit> {
        let amount = amount.filter(|swing| *swing > 0.0);
        let label = match amount {
            Some(swing) => format!("Every lane swings {:.0}%", swing * 100.0),
            None => "Song feel is straight".into(),
        };
        Ok(SongEdit::new(vec![Edit::SetFeel { amount }], label)
            .gesture(document::CoalesceKey::SongFeel, coalesce))
    }

    pub(in crate::controller::dispatch) fn apply_set_tempo(&self, bpm: f64) -> Result<SongEdit> {
        Ok(SongEdit::new(
            vec![Edit::SetTempo { bpm }],
            format!("Tempo {bpm:.1} BPM"),
        ))
    }

    /// Build atomic edits for changing the song time signature, expanding `bars` in the same
    /// transaction if a shorter meter would otherwise clip existing placements or sections.
    pub(crate) fn song_time_signature_edits(
        &self,
        time_signature: cadence_core::music::TimeSignature,
    ) -> Vec<Edit> {
        let project = self.authored_project();
        let mut candidate = project.clone();
        candidate.time_signature = time_signature;
        let min_steps = candidate.minimum_occupied_steps();
        let candidate_map = candidate.bar_map();
        let needed_bars = candidate_map
            .bars_covering(min_steps)
            .max(project.bars.get())
            .min(cadence_core::material::MAX_BARS);
        let mut edits = vec![Edit::SetTimeSignature { time_signature }];
        if needed_bars > project.bars.get() {
            edits.push(Edit::SetBars { bars: needed_bars });
        }
        edits
    }

    pub(in crate::controller::dispatch) fn apply_set_time_signature(
        &self,
        time_signature: cadence_core::music::TimeSignature,
    ) -> Result<SongEdit> {
        time_signature.validate()?;
        let edits = self.song_time_signature_edits(time_signature);
        Ok(SongEdit::new(
            edits,
            format!("Time signature {time_signature}"),
        ))
    }

    pub(in crate::controller::dispatch) fn apply_set_bars(&self, bars: u32) -> Result<SongEdit> {
        Ok(SongEdit::new(
            vec![Edit::SetBars {
                bars: bars as usize,
            }],
            format!("Song length {bars} bars"),
        ))
    }

    pub(in crate::controller::dispatch) fn apply_set_key(
        &self,
        root_midi: u8,
        scale: Vec<i8>,
    ) -> Result<SongEdit> {
        let label = format!(
            "Key {} {}",
            cadence_core::music::note_name(root_midi),
            cadence_core::music::scale_label(&scale)
        );
        Ok(SongEdit::new(
            vec![Edit::SetKey { root_midi, scale }],
            label,
        ))
    }

    pub(in crate::controller::dispatch) fn apply_set_title(
        &self,
        title: String,
    ) -> Result<SongEdit> {
        let label = format!("Song title {title}");
        Ok(SongEdit::new(vec![Edit::RenameProject { title }], label))
    }
}

/// Timing changes share validation, history and the launch choices for this project.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TimingField {
    Launch,
    Edits,
    Tolerance,
}

pub(crate) enum TimingChange {
    Set {
        launch: Option<Boundary>,
        edits: Option<EditTiming>,
        late_tolerance_steps: Option<u32>,
    },
    Reset(TimingField),
    Nudge(TimingField, i32, bool),
}

impl TimingChange {
    pub(in crate::controller::dispatch) fn plan(
        self,
        project: &Project,
    ) -> Result<Option<SongEdit>> {
        let mut timing = project.timing;
        let defaults = LiveTiming::default();
        let mut gesture = None;
        match self {
            Self::Set {
                launch,
                edits,
                late_tolerance_steps,
            } => {
                if launch.is_none() && edits.is_none() && late_tolerance_steps.is_none() {
                    return Ok(None);
                }
                timing.launch = launch.unwrap_or(timing.launch);
                timing.edits = edits.unwrap_or(timing.edits);
                timing.late_tolerance_steps =
                    late_tolerance_steps.unwrap_or(timing.late_tolerance_steps);
            }
            Self::Reset(field) => match field {
                TimingField::Launch => timing.launch = defaults.launch,
                TimingField::Edits => timing.edits = defaults.edits,
                TimingField::Tolerance => {
                    timing.late_tolerance_steps = defaults.late_tolerance_steps
                }
            },
            Self::Nudge(field, delta, repeat) => {
                gesture = Some((document::CoalesceKey::SongTiming(field), repeat));
                match field {
                    TimingField::Launch => {
                        let choices = Self::launch_choices(project);
                        let index = choices
                            .iter()
                            .position(|&b| b == timing.launch)
                            .unwrap_or_default();
                        timing.launch = choices[(index as isize + delta as isize)
                            .rem_euclid(choices.len() as isize)
                            as usize];
                    }
                    TimingField::Edits => {
                        timing.edits = match timing.edits {
                            EditTiming::Now => EditTiming::Launch,
                            EditTiming::Launch => EditTiming::Now,
                        }
                    }
                    TimingField::Tolerance => {
                        timing.late_tolerance_steps = timing
                            .late_tolerance_steps
                            .saturating_add_signed(delta)
                            .min(MAX_LATE_TOLERANCE)
                    }
                }
            }
        }
        let label = format!(
            "Live timing · launch {} · edits {} · late tolerance {} steps",
            timing.launch.label(project),
            match timing.edits {
                EditTiming::Now => "now",
                EditTiming::Launch => "follow launch",
            },
            timing.late_tolerance_steps
        );
        let edits = vec![Edit::SetLiveTiming { timing }];
        let plan = SongEdit::new(edits, label);
        Ok(Some(match gesture {
            Some((key, repeat)) => plan.gesture(key, repeat),
            None => plan,
        }))
    }
    /// Ordered live-launch quantization choices: standard musical grid boundaries plus
    /// `Boundary::Cycle { node }` for every named/shared node in the current project.
    fn launch_choices(project: &Project) -> Vec<Boundary> {
        let mut choices = vec![
            Boundary::Now,
            Boundary::Beat,
            Boundary::Bar,
            Boundary::Bars { count: 2 },
            Boundary::Bars { count: 4 },
            Boundary::Bars { count: 8 },
        ];
        let current = project.timing.launch;
        if matches!(current, Boundary::Bars { .. }) && !choices.contains(&current) {
            choices.push(current);
        }
        for node in &project.nodes {
            if !project.is_inline_node(node.id) || current == (Boundary::Cycle { node: node.id }) {
                choices.push(Boundary::Cycle { node: node.id });
            }
        }
        choices
    }
}
