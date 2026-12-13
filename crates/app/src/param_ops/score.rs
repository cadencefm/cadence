//! Structural Score edits and scoped values. A pin changes a parameter for a section or
//! visit, without rewriting the parameter's base value or riding its live modulation.
use super::*;
use cadence_core::material::MAX_DERIVED_OFFSET;
use cadence_core::music::TimeSignature;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinScope {
    Section(Id),
    Instance(Id),
}

impl PinScope {
    pub(crate) fn label(self, project: &Project) -> Result<String> {
        let (section, step) = match self {
            Self::Section(id) => (id, None),
            Self::Instance(id) => {
                let visit = project.instance(id).context("Section instance missing")?;
                (visit.section, Some(visit.start_step))
            }
        };
        let name = &project.section(section).context("Section missing")?.name;
        Ok(match step {
            Some(step) => {
                let bar = project.bar_map().bar_at_step(u64::from(step)).bar + 1;
                format!("{name} @ bar {bar}")
            }
            None => name.clone(),
        })
    }

    pub(crate) fn kind(self) -> &'static str {
        match self {
            Self::Section(_) => "SECTION",
            Self::Instance(_) => "INSTANCE",
        }
    }

    pub(crate) fn values(self, project: &Project) -> Result<&[(ParamRef, f32)]> {
        Ok(match self {
            Self::Section(id) => &project.section(id).context("Section missing")?.values,
            Self::Instance(id) => {
                &project
                    .instance(id)
                    .context("Section instance missing")?
                    .values
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScorePin {
    pub scope: PinScope,
    pub address: ParamRef,
}

impl ScorePin {
    pub(crate) fn section(section: Id, address: ParamRef) -> Self {
        Self {
            scope: PinScope::Section(section),
            address,
        }
    }

    pub(crate) fn instance(instance: Id, address: ParamRef) -> Self {
        Self {
            scope: PinScope::Instance(instance),
            address,
        }
    }

    pub(crate) fn value(self, project: &Project) -> Result<Option<f32>> {
        Ok(self
            .scope
            .values(project)?
            .iter()
            .rev()
            .find(|(a, _)| *a == self.address)
            .map(|(_, value)| *value))
    }
}

/// One editable property of the score. Structural properties cannot be modulation targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreControl {
    PlacementScope(Id),
    PlacementContext(Id),
    PlacementStart(Id),
    PlacementLength(Id),
    PlacementPhase(Id),
    PlacementOffset(Id),
    SectionLength(Id),
    SectionRepeat(Id),
    SectionKey(Id),
    SectionTimeSignature(Id),
    Pin(ScorePin),
}

impl App {
    /// The written value to edit. An unpinned instance starts at its section's pin.
    pub(crate) fn score_pin_native(&self, pin: ScorePin) -> Result<f32> {
        let project = self.project();
        if let Some(value) = pin.value(project)? {
            return Ok(value);
        }
        if let PinScope::Instance(id) = pin.scope {
            let instance = project.instance(id).context("Section instance missing")?;
            if let Some(value) =
                project.section_value_at(pin.address, u64::from(instance.start_step))
            {
                return Ok(value);
            }
        }
        self.effective_base_native(pin.address)
            .or_else(|| self.default_param_native(pin.address))
            .context("Parameter target missing")
    }

    pub(crate) fn set_score_pin(
        &mut self,
        pin: ScorePin,
        value: Option<f32>,
        coalesce: Option<bool>,
    ) -> Result<Outcome> {
        let project = self.project();
        let ScorePin { scope, address } = pin;
        project.validate_address(address)?;
        let owner = scope.label(project)?;
        let label = match value {
            Some(native) => format!("{owner} · {}", self.describe_param(address, native)),
            None => format!("Cleared {owner} · {}", self.param_label(address)),
        };
        let edit = match scope {
            PinScope::Section(section) => Edit::SetSectionValue {
                section,
                address,
                value,
            },
            PinScope::Instance(instance) => Edit::SetInstanceValue {
                instance,
                address,
                value,
            },
        };
        match coalesce {
            Some(merge) => self.apply(Write::Gesture(
                vec![edit],
                label,
                document::CoalesceKey::ScorePin(pin),
                merge,
            )),
            None => self.apply(Write::Project(vec![edit], label)),
        }
    }

    /// Append a shared visit after the last section in the form.
    pub(crate) fn append_section_pass(&mut self, section: Id) -> Result<Outcome> {
        let project = self.project();
        let end = project
            .instances
            .iter()
            .filter_map(|i| {
                project
                    .section(i.section)
                    .map(|s| i.start_step.saturating_add(s.length_steps))
            })
            .max()
            .unwrap_or(0);
        self.apply(Action::PlaceSection {
            section,
            start_step: end,
        })
    }

    pub(crate) fn nudge_score_control(
        &mut self,
        target: ScoreControl,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        if direction == 0 {
            return Ok(Outcome::default());
        }
        let project = self.project();
        let sign = direction.signum();
        match target {
            ScoreControl::Pin(pin) => {
                let current = self.score_pin_native(pin)?;
                let next = self
                    .editable_parameter(pin.address)?
                    .nudge(current, direction, coarse);
                self.set_score_pin(pin, Some(next), Some(coalesce))
            }
            ScoreControl::SectionLength(section) => {
                let sec = project.section(section).context("Section missing")?;
                let steps = sec
                    .conductor
                    .time_signature
                    .unwrap_or(project.time_signature)
                    .steps_per_bar() as i64;
                let bars = if coarse { 4 } else { 1 } * i64::from(sign);
                let next = (i64::from(sec.length_steps) + bars * steps)
                    .clamp(steps, cadence_core::material::MAX_SONG_STEPS as i64)
                    as u32;
                self.apply(Request::SectionLength(section, next, coalesce))
            }
            ScoreControl::SectionRepeat(section) => {
                project.section(section).context("Section missing")?;
                if sign > 0 {
                    self.append_section_pass(section)
                } else {
                    let visits = project.instances_of(section);
                    match visits.as_slice() {
                        [_, .., last] => self.apply(Action::UnplaceSection { instance: last.id }),
                        _ => Ok(Outcome::default()),
                    }
                }
            }
            ScoreControl::SectionKey(section) => {
                let sec = project.section(section).context("Section missing")?;
                let key = match &sec.conductor.key {
                    Some(key) => Key {
                        root_midi: key.root_midi.saturating_add_signed(sign).min(127),
                        scale: key.scale.clone(),
                    },
                    None => Key {
                        root_midi: project.root_midi,
                        scale: project.scale.clone(),
                    },
                };
                self.apply(Request::SectionKey(section, key, coalesce))
            }
            ScoreControl::SectionTimeSignature(section) => {
                let meter = project
                    .section(section)
                    .context("Section missing")?
                    .conductor
                    .time_signature;
                let choices = TimeSignature::PRESETS;
                let index = choices
                    .iter()
                    .position(|&t| Some(t) == meter)
                    .map_or(0, |i| i + 1);
                let step = if coarse { 3 } else { 1 } * isize::from(sign);
                let next = (index as isize + step).rem_euclid(choices.len() as isize + 1) as usize;
                let meter = next.checked_sub(1).map(|i| choices[i]);
                self.apply(Request::SectionMeter(section, meter, coalesce))
            }
            ScoreControl::PlacementScope(id) => {
                match self.block(id).context("Placement missing")?.home {
                    Home::Section(_) => self.apply(Action::OwnSectionBlock {
                        placement: Some(id),
                    }),
                    Home::Instance(_) => self.apply(Action::RevertSectionBlock { placement: id }),
                    Home::Song => Ok(Outcome::default()),
                }
            }
            ScoreControl::PlacementContext(id) => {
                let block = self.block(id).context("Placement missing")?;
                let mut placement = block
                    .as_play()
                    .context("Silence block has no context")?
                    .clone();
                let candidates = self.context_mode_candidates(block.home);
                let index = candidates
                    .iter()
                    .position(|&mode| mode == placement.context)
                    .unwrap_or(0);
                let next = (index as isize + isize::from(sign))
                    .rem_euclid(candidates.len() as isize) as usize;
                placement.context = candidates[next];
                let label = format!("Updated {}", self.block_name(block.home, placement.node));
                let edit = self.put_placement(block.lane, placement)?;
                self.apply(Write::Gesture(
                    vec![edit],
                    label,
                    document::CoalesceKey::PlacementContext(id),
                    coalesce,
                ))
            }
            ScoreControl::PlacementStart(id) => {
                let shift = i64::from(direction) * self.placement_nudge_stride(id, coarse);
                self.reshape_placement(id, shift, 0, coalesce)
            }
            ScoreControl::PlacementLength(id) => {
                let resize = i64::from(direction) * self.placement_nudge_stride(id, coarse);
                self.reshape_placement(id, 0, resize, coalesce)
            }
            ScoreControl::PlacementPhase(id) => {
                let block = self.block(id).context("Placement missing")?;
                let current = block.phase().context("Silence block has no phase")?;
                let offset = block
                    .offset_steps()
                    .context("Silence block has no offset")?;
                let phases = block.home.phases();
                let next = phases
                    .iter()
                    .position(|&p| p == current)
                    .map_or(0, |index| {
                        (index as isize + isize::from(direction)).rem_euclid(phases.len() as isize)
                            as usize
                    });
                let phase = phases[next];
                self.apply(Write::Gesture(
                    vec![self.put_placement_clock(id, phase, offset)?],
                    format!("Placement phase → {}", phase.label()),
                    document::CoalesceKey::PlacementPhase(id),
                    coalesce,
                ))
            }
            ScoreControl::PlacementOffset(id) => {
                let block = self.block(id).context("Placement missing")?;
                let current = block
                    .offset_steps()
                    .context("Silence block has no offset")?;
                let stride = if coarse {
                    self.placement_nudge_stride(id, true)
                } else {
                    1
                };
                let offset = current.saturating_add(i32::from(direction) * stride as i32);
                self.set_score_offset(
                    id,
                    offset,
                    Some((document::CoalesceKey::PlacementOffset(id), coalesce)),
                )
            }
        }
    }

    pub(crate) fn set_score_offset(
        &mut self,
        placement: Id,
        offset: i32,
        coalesce: Option<(document::CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let limit = MAX_DERIVED_OFFSET as i32;
        let offset = offset.clamp(-limit, limit);
        let phase = self
            .block(placement)
            .context("Placement missing")?
            .phase()
            .context("Silence block has no offset")?;
        let edit = self.put_placement_clock(placement, phase, offset)?;
        let label = format!("Placement offset → {offset:+} steps");
        match coalesce {
            Some((key, merge)) => self.apply(Write::Gesture(vec![edit], label, key, merge)),
            None => self.apply(Write::Project(vec![edit], label)),
        }
    }

    pub(crate) fn reset_score_control(&mut self, target: ScoreControl) -> Result<Outcome> {
        match target {
            ScoreControl::Pin(pin) => self.set_score_pin(pin, None, None),
            ScoreControl::SectionKey(id) => self.apply(Action::SetSectionKey {
                section: id,
                key: None,
            }),
            ScoreControl::SectionTimeSignature(id) => self.apply(Action::SetSectionTimeSignature {
                section: id,
                time_signature: None,
            }),
            ScoreControl::PlacementContext(id) => {
                let block = self.block(id).context("Placement missing")?;
                let mut placement = block
                    .as_play()
                    .context("Silence block has no context")?
                    .clone();
                placement.context = if block.home == Home::Song {
                    ContextMode::Follow
                } else {
                    ContextMode::Own
                };
                let edit = self.put_placement(block.lane, placement)?;
                self.apply(Write::Project(vec![edit], "Reset placement context".into()))
            }
            ScoreControl::PlacementScope(id) => {
                match self.block(id).context("Placement missing")?.home {
                    Home::Instance(_) => self.apply(Action::RevertSectionBlock { placement: id }),
                    Home::Section(_) | Home::Song => Ok(Outcome::default()),
                }
            }
            ScoreControl::PlacementOffset(id) => self.set_score_offset(id, 0, None),
            ScoreControl::PlacementPhase(id) => {
                let block = self.block(id).context("Placement missing")?;
                let offset = block.offset_steps().context("Silence block has no phase")?;
                let phase = block.home.phases()[0];
                self.apply(Write::Project(
                    vec![self.put_placement_clock(id, phase, offset)?],
                    format!("Reset placement phase → {}", phase.label()),
                ))
            }
            ScoreControl::PlacementStart(_)
            | ScoreControl::PlacementLength(_)
            | ScoreControl::SectionLength(_)
            | ScoreControl::SectionRepeat(_) => Ok(Outcome::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_nudges_start_at_the_parent_section_and_reset_to_inheritance() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("pins.json")).unwrap();
        let visit = &app.project().instances[0];
        let address = ParamRef::Out {
            rack: RackRef::Rack(app.project().racks[0].id),
            param: OutParam::Pan,
        };
        let shared = ScorePin::section(visit.section, address);
        let local = ScorePin::instance(visit.id, address);
        let written = app.read_param_native(address);
        app.set_score_pin(shared, Some(0.6), None).unwrap();
        assert_eq!(local.value(app.project()).unwrap(), None);
        assert_eq!(app.score_pin_native(local).unwrap(), 0.6);
        let control = ControlTarget::Score(ScoreControl::Pin(local));
        assert_eq!(control.parameter(), Some(address));
        app.nudge_control_target(control, 1, false, false).unwrap();
        assert!(local.value(app.project()).unwrap().unwrap() > 0.6);
        assert_eq!(shared.value(app.project()).unwrap(), Some(0.6));
        app.reset_score_control(ScoreControl::Pin(local)).unwrap();
        assert_eq!(local.value(app.project()).unwrap(), None);
        assert_eq!(app.score_pin_native(local).unwrap(), 0.6);
        assert_eq!(app.read_param_native(address), written);
    }

    #[test]
    fn section_key_nudges_respect_the_authored_octave() {
        let mut project = Project::demo();
        let key = Key {
            root_midi: 84,
            scale: project.scale.clone(),
        };
        let section = project.sections[0].id;
        project.sections[0].conductor.key = Some(key);
        let mut app = App::new_in_memory(project, PathBuf::from("key.json")).unwrap();
        app.nudge_score_control(ScoreControl::SectionKey(section), 1, false, false)
            .unwrap();
        assert_eq!(
            app.project()
                .section(section)
                .unwrap()
                .conductor
                .key
                .as_ref()
                .unwrap()
                .root_midi,
            85
        );
    }
}
