//! Structural Score edits and scoped values. A pin changes a parameter for a section or
//! visit, without rewriting the parameter's base value or riding its live modulation.
use super::*;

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

impl Parameters<'_> {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_nudges_start_at_the_parent_section_and_reset_to_inheritance() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("pins.json")).unwrap();
        let visit = &app.document().project().instances[0];
        let address = ParamRef::Out {
            rack: RackRef::Rack(app.document().project().racks[0].id),
            param: OutParam::Pan,
        };
        let shared = ScorePin::section(visit.section, address);
        let local = ScorePin::instance(visit.id, address);
        let written = app.parameters().read_param_native(address);
        app.author(ScoreGesture::Pin {
            pin: shared,
            value: Some(0.6),
        })
        .unwrap();
        assert_eq!(local.value(app.document().project()).unwrap(), None);
        assert_eq!(app.parameters().score_pin_native(local).unwrap(), 0.6);
        app.author(ScoreGesture::Nudge {
            target: ScoreControl::Pin(local),
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        assert!(local.value(app.document().project()).unwrap().unwrap() > 0.6);
        assert_eq!(shared.value(app.document().project()).unwrap(), Some(0.6));
        app.author(ScoreGesture::Reset(ScoreControl::Pin(local)))
            .unwrap();
        assert_eq!(local.value(app.document().project()).unwrap(), None);
        assert_eq!(app.parameters().score_pin_native(local).unwrap(), 0.6);
        assert_eq!(app.parameters().read_param_native(address), written);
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
        app.author(crate::ScoreGesture::Nudge {
            target: ScoreControl::SectionKey(section),
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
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
