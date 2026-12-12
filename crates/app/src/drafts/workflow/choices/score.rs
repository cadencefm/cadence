//! Placement, launch phase, lane and section choices.
use super::{
    push_typed_nodes, Id, NodeType, PhaseMode, Project, RefChoice, Rows, ValueUnit, WorkflowDraft,
};

impl WorkflowDraft {
    pub(super) fn phases(&self, _project: &Project, out: &mut Rows<'_, PhaseMode>) {
        let section = matches!(self.kind, super::WorkflowKind::EditLaunchable { .. })
            .then_some(PhaseMode::Section);
        for phase in cadence_core::material::Home::Song
            .phases()
            .iter()
            .copied()
            .chain(section)
        {
            let (key, detail) = match phase {
                PhaseMode::Song => ('s', "Keep the source cycle aligned to the song"),
                PhaseMode::Section => ('c', "Follow each section from its first step"),
                PhaseMode::Restart => ('r', "Start the source cycle at this entrance"),
            };
            out.shortcut(key, phase.label(), detail, phase);
        }
    }

    pub(super) fn harmonies(&self, project: &Project, out: &mut Rows<'_, Option<Id>>) {
        let song_harmony = project.harmony.and_then(|id| project.node(id)).map_or_else(
            || "Inherit song harmony (none set)".into(),
            |n| format!("Inherit song harmony ({})", n.display_name()),
        );
        out.shortcut('n', "None (Song)", song_harmony, None);
        push_typed_nodes(
            project,
            NodeType::Values(ValueUnit::Degrees),
            "Degrees",
            |id, label, detail| {
                out.item(Some(id), label, detail, Some(id));
            },
        );
    }

    pub(super) fn notes(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        push_typed_nodes(project, NodeType::Notes, "Notes", |id, label, detail| {
            out.existing(id, label, detail);
        });
        out.create(
            "New Notes (inline)",
            "Blank unnamed 1-pointer Notes node; enter notes right after creation",
        );
    }

    pub(super) fn lanes(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        for l in &project.lanes {
            let rack_name = project.rack(l.rack).map_or("Missing", |r| r.name.as_str());
            out.existing(
                l.id,
                l.name.clone(),
                format!(
                    "{rack_name} · {} placements · {} launch · #{}",
                    l.placements.len(),
                    l.launch.len(),
                    l.id
                ),
            );
        }
        out.create(
            "New lane",
            "Independent arrangement lane targeting a Sound Rack",
        );
    }

    pub(super) fn lane_sources(&self, project: &Project, out: &mut Rows<'_, Id>) {
        for l in &project.lanes {
            let rack_name = project.rack(l.rack).map_or("Missing", |r| r.name.as_str());
            out.item(
                Some(l.id),
                l.name.clone(),
                format!("Lane → {rack_name} · #{}", l.id),
                l.id,
            );
        }
    }
}
