//! Where the song's sections lie, and how far a change to a block reaches.
//!
//! Every answer comes from the project alone. The cursor, the playhead and the current
//! selection belong to the caller, which passes in the step or block it means.
use anyhow::{Context, Result};
use cadence_core::material::{
    Block, BlockKind, Home, Id, InstanceAt, Project, Section, SectionInstance,
};

/// A section as it lies on the song: one instance with what its definition gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlacedSection {
    pub instance: Id,
    pub section: Id,
    pub name: String,
    pub start_step: u32,
    pub length_steps: u32,
}

impl PlacedSection {
    /// The step after the last one this instance covers.
    pub fn end_step(&self) -> u32 {
        self.start_step + self.length_steps
    }

    /// The instance's span as a loop region.
    pub fn region(&self) -> (u32, u32) {
        (self.start_step, self.end_step())
    }

    /// The instance's span in bars, as `bar 3` or `bars 3–6`.
    pub fn bars_label(&self, bar_map: &cadence_core::material::BarMap) -> String {
        let start_bar = bar_map.bar_at_step(u64::from(self.start_step)).bar + 1;
        let end_bar = bar_map
            .bars_covering(u64::from(self.end_step()))
            .max(start_bar);
        if start_bar == end_bar {
            format!("bar {start_bar}")
        } else {
            format!("bars {start_bar}–{end_bar}")
        }
    }
}

impl From<(&InstanceAt, &Section)> for PlacedSection {
    fn from((instance, section): (&InstanceAt, &Section)) -> Self {
        Self {
            instance: instance.id,
            section: section.id,
            name: section.name.clone(),
            start_step: instance.start_step,
            length_steps: section.length_steps,
        }
    }
}

impl From<(&SectionInstance, &Section)> for PlacedSection {
    fn from((instance, section): (&SectionInstance, &Section)) -> Self {
        Self {
            instance: instance.id,
            section: section.id,
            name: section.name.clone(),
            start_step: instance.start_step,
            length_steps: section.length_steps,
        }
    }
}

/// The song's sections in the order they are heard.
#[derive(Clone, Copy)]
pub(crate) struct SongForm<'a> {
    project: &'a Project,
}

impl<'a> SongForm<'a> {
    pub(crate) fn new(project: &'a Project) -> Self {
        Self { project }
    }

    /// Every placed section in the order the song plays them.
    pub(crate) fn placed(&self) -> Vec<PlacedSection> {
        self.project
            .form()
            .into_iter()
            .map(PlacedSection::from)
            .collect()
    }

    /// The section placed under `song_step`, if any.
    pub(crate) fn at(&self, song_step: u64) -> Option<PlacedSection> {
        self.project.instance_at(song_step).map(PlacedSection::from)
    }

    /// The instance of `section` that covers `song_step`.
    pub(crate) fn covering(&self, section: Id, song_step: u32) -> Option<PlacedSection> {
        self.placed().into_iter().find(|placed| {
            placed.section == section && (placed.start_step..placed.end_step()).contains(&song_step)
        })
    }

    /// The section a jump to `song_step` lands on: the one with an instance starting there.
    pub(crate) fn section_starting_at(&self, song_step: u64) -> Option<Id> {
        self.project
            .instances
            .iter()
            .find(|instance| u64::from(instance.start_step) == song_step)
            .map(|instance| instance.section)
    }

    /// A definition opens at its first visit. An instance opens at that exact visit.
    pub(crate) fn resolve(&self, id: Id) -> Option<PlacedSection> {
        let mut placed = self.placed();
        let index = placed
            .iter()
            .position(|p| p.instance == id)
            .or_else(|| placed.iter().position(|p| p.section == id))?;
        Some(placed.swap_remove(index))
    }

    /// The instance a block written to `home` is seen in, with its section.
    pub(crate) fn placed_in(&self, home: Home) -> Option<PlacedSection> {
        let instance = home.instance()?;
        let section = self.project.section(instance.section)?;
        Some(PlacedSection::from((&instance, section)))
    }

    /// A visit is numbered in musical order, independent of storage order.
    pub(crate) fn visit_label(&self, id: Id) -> Option<String> {
        let visit = self.project.instance(id)?;
        let name = &self.project.section(visit.section)?.name;
        let mut count = 0;
        let mut earlier = 0;
        for sibling in self
            .project
            .instances
            .iter()
            .filter(|s| s.section == visit.section)
        {
            count += 1;
            earlier += usize::from(sibling.start_step < visit.start_step);
        }
        Some(if count > 1 {
            format!("{name} #{}", earlier + 1)
        } else {
            name.clone()
        })
    }

    /// The question to ask before deleting section `id`.
    pub(crate) fn delete_question(&self, id: Id) -> Result<String> {
        let section = self.project.section(id).context("Section missing")?;
        let placed: Vec<PlacedSection> = self
            .placed()
            .into_iter()
            .filter(|placed| placed.section == id)
            .collect();
        let range = match placed.as_slice() {
            [] => "not placed".to_string(),
            [only] => only.bars_label(&self.project.bar_map()),
            several => format!("placed {} times", several.len()),
        };
        Ok(format!("Delete section '{}' ({range})?", section.name))
    }

    /// Who a change to the block written to `home` reaches, said when the block is opened.
    /// Nothing for a placement of the song.
    pub(crate) fn block_reach(&self, home: Home) -> Option<String> {
        let name = self.placed_in(home)?.name;
        Some(if matches!(home, Home::Instance(_)) {
            format!("This block is this {name}'s own · changes stay here · Revert to share with every {name}")
        } else {
            format!("This block is {name}'s · changes reach every {name} · Scope row makes it this one's")
        })
    }

    /// Where a status line says a block is: `in every Verse`, `in this Verse`.
    fn whose(&self, home: Home) -> Option<String> {
        let name = self.placed_in(home)?.name;
        let whose = if matches!(home, Home::Instance(_)) {
            "this"
        } else {
            "every"
        };
        Some(format!("in {whose} {name}"))
    }

    /// What a status line calls a block that plays `node` and is written to `home`:
    /// `placement` on the song, `Lead in every Verse`, `Lead in this Verse`.
    pub(crate) fn block_name(&self, home: Home, node: Id) -> String {
        match self.whose(home) {
            Some(whose) => format!("{} {whose}", self.project.node_name(node)),
            None => "placement".into(),
        }
    }

    /// What a status line calls any `Block` (placed node or explicit silence).
    pub(crate) fn block_label(&self, block: &Block) -> String {
        match &block.kind {
            BlockKind::Play { placement, .. } => self.block_name(block.home, placement.node),
            BlockKind::Silence { .. } => match self.whose(block.home) {
                Some(whose) => format!("Silence {whose}"),
                None => "silence".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSE: Id = 200;
    const BREAK: Id = 201;

    /// Verse at bars 1 and 5, stored out of order, with a break between them.
    fn project() -> Project {
        let mut project = Project::empty();
        project.bars = 8.try_into().unwrap();
        project.sections.push(Section::new(VERSE, "Verse", 32));
        project.sections.push(Section::new(BREAK, "Break", 32));
        for (id, section, start) in [(402, VERSE, 64), (400, VERSE, 0), (401, BREAK, 32)] {
            project
                .instances
                .push(SectionInstance::new(id, section, start));
        }
        project
    }

    #[test]
    fn visits_are_found_and_numbered_in_the_order_they_are_heard() {
        let project = project();
        let form = SongForm::new(&project);
        let heard: Vec<Id> = form.placed().iter().map(|p| p.instance).collect();
        assert_eq!(heard, [400, 401, 402]);
        assert_eq!(form.visit_label(402).as_deref(), Some("Verse #2"));
        assert_eq!(form.visit_label(401).as_deref(), Some("Break"));

        assert_eq!(form.resolve(VERSE).unwrap().instance, 400);
        assert_eq!(form.resolve(402).unwrap().instance, 402);
        assert_eq!(form.at(63).unwrap().instance, 401);
        assert!(form.at(96).is_none());
        assert_eq!(form.covering(VERSE, 95).unwrap().instance, 402);
        assert!(form.covering(VERSE, 40).is_none());
        assert_eq!(form.section_starting_at(64), Some(VERSE));
        assert_eq!(form.section_starting_at(65), None);
    }

    #[test]
    fn a_block_says_whether_a_change_reaches_every_visit_or_this_one() {
        let project = project();
        let form = SongForm::new(&project);
        let visit = InstanceAt {
            id: 402,
            section: VERSE,
            start_step: 64,
        };
        let silence = |home| {
            form.block_label(&Block {
                lane: 1,
                kind: BlockKind::Silence {
                    id: 9,
                    start_step: 0,
                    length_steps: 16,
                },
                home,
            })
        };
        assert_eq!(silence(Home::Section(visit)), "Silence in every Verse");
        assert_eq!(silence(Home::Instance(visit)), "Silence in this Verse");
        assert_eq!(silence(Home::Song), "silence");
        assert!(form.block_reach(Home::Song).is_none());
        let shared = form.block_reach(Home::Section(visit)).unwrap();
        let own = form.block_reach(Home::Instance(visit)).unwrap();
        assert!(shared.contains("reach every Verse"), "{shared}");
        assert!(own.contains("stay here"), "{own}");
    }

    #[test]
    fn deleting_a_section_says_how_much_of_the_song_uses_it() {
        let mut project = project();
        let ask = |project: &Project, id| SongForm::new(project).delete_question(id).unwrap();
        assert_eq!(
            ask(&project, VERSE),
            "Delete section 'Verse' (placed 2 times)?"
        );
        assert_eq!(ask(&project, BREAK), "Delete section 'Break' (bars 3–4)?");
        project.instances.clear();
        assert_eq!(ask(&project, BREAK), "Delete section 'Break' (not placed)?");
        assert!(SongForm::new(&project).delete_question(999).is_err());
    }
}
