//! Section, instance conductor, and scoped node-override planners.
use crate::document::SongEdit;
use crate::workspace::EditFocus;
use crate::*;
use cadence_core::material::{ConductorSlots, MAX_NAME_LEN};
use cadence_core::params::ConductorSlotParam;

fn validate_conductor_slots(project: &Project, conductor: &ConductorSlots) -> Result<()> {
    if let Some(hid) = conductor.harmony {
        ensure!(project.node(hid).is_some(), "Harmony node missing");
    }
    if let Some(bpm) = conductor.tempo {
        ensure!(bpm.is_finite(), "Section tempo must be finite");
        ConductorSlotParam::Tempo.validate_native(bpm as f32)?;
    }
    if let Some(feel) = conductor.feel {
        ConductorSlotParam::Feel.validate_native(feel)?;
    }
    Ok(())
}

impl Document {
    pub(in crate::controller::dispatch) fn apply_create_section(
        &self,
        name: String,
        start_step: u32,
        length_steps: u32,
    ) -> Result<SongEdit> {
        let clean = crate::drafts::form::validate_printable_name("Section", &name, MAX_NAME_LEN)?;
        ensure!(
            !self
                .authored_project()
                .sections
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&clean)),
            "Section '{clean}' exists"
        );
        let ids = self.fresh_ids(2)?;
        let label = format!("Created section {clean} and placed it");
        let mut edits = self.grow_song_to(start_step.saturating_add(length_steps));
        edits.push(Edit::PutSection {
            section: Section::new(ids[0], clean, length_steps),
        });
        edits.push(Edit::PutInstance {
            instance: SectionInstance::new(ids[1], ids[0], start_step),
        });
        Ok(SongEdit::new(edits, label))
    }

    pub(in crate::controller::dispatch) fn apply_place_section(
        &self,
        section_id: Id,
        start_step: u32,
    ) -> Result<SongEdit> {
        let section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let id = self.fresh_ids(1)?[0];
        let instance = SectionInstance::new(id, section.id, start_step);
        let label = format!(
            "Placed {} at bar {}",
            section.name,
            self.authored_project()
                .bar_map()
                .bar_at_step(u64::from(start_step))
                .bar
                + 1
        );
        let mut edits = self.grow_song_to(start_step.saturating_add(section.length_steps));
        edits.push(Edit::PutInstance { instance });
        Ok(SongEdit::new(edits, label).focus(EditFocus::Score))
    }

    pub(in crate::controller::dispatch) fn apply_unplace_section(
        &self,
        instance_id: Id,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let section = project
            .section(instance.section)
            .context("Section missing")?;
        let name = section.name.clone();
        let left = project.instances_of(section.id).len().saturating_sub(1);
        let has_local = !instance.overrides.is_empty()
            || !instance.conductor.is_empty()
            || !instance.values.is_empty();
        let label = format!(
            "Took {name} off bar {} · {left} left{}",
            project
                .bar_map()
                .bar_at_step(u64::from(instance.start_step))
                .bar
                + 1,
            if has_local {
                " · what it played of its own went with it"
            } else {
                ""
            }
        );
        Ok(
            SongEdit::new(vec![Edit::RemoveInstance { id: instance_id }], label)
                .focus(EditFocus::Score),
        )
    }

    pub(in crate::controller::dispatch) fn apply_move_section_instance(
        &self,
        instance_id: Id,
        start_step: u32,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let section = project
            .section(instance.section)
            .context("Section missing")?
            .clone();
        let moved = SectionInstance {
            start_step,
            ..instance
        };
        let label = format!(
            "Moved {} to bar {}",
            section.name,
            project.bar_map().bar_at_step(u64::from(start_step)).bar + 1
        );
        let mut edits = self.grow_song_to(start_step.saturating_add(section.length_steps));
        edits.push(Edit::PutInstance { instance: moved });
        Ok(SongEdit::new(edits, label).focus(EditFocus::Score))
    }

    fn plan_section_update(
        &self,
        section: Section,
        label: String,
        coalesce: Option<(document::CoalesceKey, bool)>,
    ) -> Result<SongEdit> {
        let last_end = self
            .authored_project()
            .instances_of(section.id)
            .last()
            .map_or(0, |instance| {
                instance.start_step.saturating_add(section.length_steps)
            });
        let mut edits = self.grow_song_to(last_end);
        edits.push(Edit::PutSection { section });
        let plan = SongEdit::new(edits, label);
        Ok(match coalesce {
            Some((key, merge)) => plan.gesture(key, merge),
            None => plan,
        })
    }

    pub(in crate::controller::dispatch) fn apply_rename_section(
        &self,
        section_id: Id,
        name: String,
    ) -> Result<SongEdit> {
        let trimmed = self.validate_entity_rename(EntityRef::Section(section_id), &name)?;
        let mut section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let old = section.name.clone();
        section.name = trimmed.clone();
        self.plan_section_update(section, format!("Renamed section {old} → {trimmed}"), None)
    }

    pub(in crate::controller::dispatch) fn apply_resize_section(
        &self,
        section_id: Id,
        length_steps: u32,
        coalesce: Option<bool>,
    ) -> Result<SongEdit> {
        ensure!(length_steps > 0, "Section length must be at least 1 bar");
        let mut section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let sec_spb = section
            .conductor
            .time_signature
            .unwrap_or(self.authored_project().time_signature)
            .steps_per_bar() as u32;
        section.length_steps = length_steps;
        let label = format!(
            "Resized {} → {} bars",
            section.name,
            length_steps.div_ceil(sec_spb)
        );
        let out = self.plan_section_update(
            section,
            label,
            coalesce.map(|merge| (document::CoalesceKey::SectionLength(section_id), merge)),
        )?;
        Ok(out.focus(EditFocus::Score))
    }

    pub(in crate::controller::dispatch) fn apply_set_section_key(
        &self,
        section_id: Id,
        key: Option<cadence_core::material::Key>,
        coalesce: Option<bool>,
    ) -> Result<SongEdit> {
        let mut section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.key = key;
        let label = match &section.conductor.key {
            Some(k) => format!(
                "{} key → {} {}",
                section.name,
                cadence_core::music::note_name(k.root_midi()),
                cadence_core::music::scale_label(k.scale())
            ),
            None => format!("{} key → Song", section.name),
        };
        self.plan_section_update(
            section,
            label,
            coalesce.map(|merge| (document::CoalesceKey::SectionKey(section_id), merge)),
        )
    }

    pub(in crate::controller::dispatch) fn apply_set_section_harmony(
        &self,
        section_id: Id,
        harmony: Option<Id>,
    ) -> Result<SongEdit> {
        if let Some(nid) = harmony {
            ensure!(self.authored_project().node(nid).is_some(), "Node missing");
        }
        let mut section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.harmony = harmony;
        let label = match harmony.and_then(|nid| self.authored_project().node(nid)) {
            Some(node) => format!("{} harmony → {}", section.name, node.display_name()),
            None => format!("{} harmony → Song", section.name),
        };
        self.plan_section_update(section, label, None)
    }

    pub(in crate::controller::dispatch) fn apply_set_section_tempo(
        &self,
        section_id: Id,
        bpm: Option<f64>,
    ) -> Result<SongEdit> {
        if let Some(v) = bpm {
            ensure!(v.is_finite(), "Section tempo must be finite");
            ConductorSlotParam::Tempo.validate_native(v as f32)?;
        }
        let mut section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.tempo = bpm;
        let label = match bpm {
            Some(v) => format!("{} tempo → {v:.1} BPM", section.name),
            None => format!("{} tempo → Song", section.name),
        };
        self.plan_section_update(section, label, None)
    }

    pub(in crate::controller::dispatch) fn apply_set_section_time_signature(
        &self,
        section_id: Id,
        time_signature: Option<cadence_core::music::TimeSignature>,
        coalesce: bool,
    ) -> Result<SongEdit> {
        if let Some(ts) = time_signature {
            ts.validate()?;
        }
        let project = self.authored_project();
        let mut section = project
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.time_signature = time_signature;
        let label = match time_signature {
            Some(ts) => format!("{} meter → {ts}", section.name),
            None => format!("{} meter → Song", section.name),
        };
        let mut candidate = project.clone();
        if let Some(s) = candidate.sections.iter_mut().find(|s| s.id == section.id) {
            s.conductor.time_signature = time_signature;
        }
        let min_steps = candidate.minimum_occupied_steps();
        let candidate_map = candidate.bar_map();
        let needed_bars = candidate_map
            .bars_covering(min_steps)
            .max(candidate.bars.get())
            .min(cadence_core::material::MAX_BARS);
        let mut edits = vec![Edit::PutSection { section }];
        if needed_bars > project.bars.get() {
            edits.push(Edit::SetBars { bars: needed_bars });
        }
        Ok(SongEdit::new(edits, label).gesture(
            document::CoalesceKey::SectionTimeSignature(section_id),
            coalesce,
        ))
    }

    pub(in crate::controller::dispatch) fn apply_set_section_feel(
        &self,
        section_id: Id,
        amount: Option<f32>,
    ) -> Result<SongEdit> {
        if let Some(v) = amount {
            ConductorSlotParam::Feel.validate_native(v)?;
        }
        let mut section = self
            .authored_project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        // Preserve `Some(0.0)` explicitly: a section can override a swung Song to straight.
        section.conductor.feel = amount;
        let label = match amount {
            Some(v) if v <= 0.0 => format!("{} feel → Straight", section.name),
            Some(v) => format!("{} feel → {:.0}%", section.name, v * 100.0),
            None => format!("{} feel → Song", section.name),
        };
        self.plan_section_update(section, label, None)
    }

    pub(in crate::controller::dispatch) fn apply_set_instance_conductor(
        &self,
        instance_id: Id,
        conductor: ConductorSlots,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        validate_conductor_slots(project, &conductor)?;
        let mut instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let sec_name = project
            .section(instance.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        instance.conductor = conductor;
        Ok(SongEdit::new(
            vec![Edit::PutInstance { instance }],
            format!("Updated conductor overrides on {sec_name}"),
        ))
    }

    pub(in crate::controller::dispatch) fn apply_set_section_node_override(
        &self,
        section_id: Id,
        target: Id,
        replacement: Option<Id>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let sec_name = project
            .section(section_id)
            .context("Section missing")?
            .name
            .clone();
        let target_name = project
            .node(target)
            .context("Target node missing")?
            .display_name();
        let label = match replacement {
            Some(rep) => {
                let rep_name = project
                    .node(rep)
                    .context("Replacement node missing")?
                    .display_name();
                format!("{sec_name} · {target_name} → {rep_name}")
            }
            None => format!("Cleared {sec_name} · {target_name} override"),
        };
        Ok(SongEdit::new(
            vec![Edit::SetSectionNodeOverride {
                section: section_id,
                target,
                replacement,
            }],
            label,
        ))
    }

    pub(in crate::controller::dispatch) fn apply_set_instance_node_override(
        &self,
        instance_id: Id,
        target: Id,
        replacement: Option<Id>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?;
        let sec_name = project
            .section(instance.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        let target_name = project
            .node(target)
            .context("Target node missing")?
            .display_name();
        let label = match replacement {
            Some(rep) => {
                let rep_name = project
                    .node(rep)
                    .context("Replacement node missing")?
                    .display_name();
                format!("This {sec_name} · {target_name} → {rep_name}")
            }
            None => format!("Cleared this {sec_name} · {target_name} override"),
        };
        Ok(SongEdit::new(
            vec![Edit::SetInstanceNodeOverride {
                instance: instance_id,
                target,
                replacement,
            }],
            label,
        ))
    }
}
