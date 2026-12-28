//! Deleting an object and everything that cannot stay without it.
use crate::confirm::ConfirmAction;
use crate::layout::MaterialEditScope;
use crate::song_form::SongForm;
use crate::{App, Detail, Outcome};
use anyhow::{Context, Result};
use cadence_core::material::{Boundary, ContextMode, Edit, Id, Project};
use cadence_core::mixer::{EffectDevice, EffectKind, RackRef, RackRole};
use std::collections::HashSet;

/// An object that can take other work with it, so deleting it may ask first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    Rack(Id),
    Effect(Id),
    Node(Id),
    Lane(Id),
    Section(Id),
}

impl Removal {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Rack(_) => "DELETE RACK",
            Self::Effect(_) => "DELETE EFFECT",
            Self::Node(_) => "DELETE NODE",
            Self::Lane(_) => "DELETE LANE",
            Self::Section(_) => "DELETE SECTION",
        }
    }

    /// What is deleted, in the words of the question and of the result.
    pub(crate) fn subject(self, project: &Project) -> Result<String> {
        Ok(match self {
            Self::Rack(id) => {
                let rack = project.rack(id).context("Rack missing")?;
                format!("{} Rack '{}'", rack.role().label(), rack.name)
            }
            Self::Effect(id) => {
                let (owner, effect) = project.device(id).context("Effect missing")?;
                let rack = project.rack_name(owner).context("Rack missing")?;
                format!("effect '{}' on {rack}", effect.name)
            }
            Self::Node(id) => {
                let node = project.node(id).context("Node missing")?;
                match originals(project, id).first() {
                    Some(&original) if !node.is_named() => {
                        format!("this copy of '{}'", project.node_name(original))
                    }
                    _ => format!("node '{}'", node.display_name()),
                }
            }
            Self::Lane(id) => format!("lane '{}'", project.lane(id).context("Lane missing")?.name),
            Self::Section(id) => {
                let section = project.section(id).context("Section missing")?;
                let place = SongForm::new(project).whereabouts(id);
                format!("section '{}' ({place})", section.name)
            }
        })
    }

    /// The edits that delete it. The song model itself clears what points at a deleted object,
    /// such as automation, Macro links, sends and ducks.
    pub(crate) fn edits(self, project: &Project) -> Result<Vec<Edit>> {
        self.subject(project)?;
        Ok(match self {
            Self::Rack(id) => {
                let lanes = project.lanes.iter().filter(|lane| lane.rack == id);
                let lanes = lanes.map(|lane| Edit::RemoveLane { id: lane.id });
                lanes.chain([Edit::RemoveRack { id }]).collect()
            }
            Self::Effect(device) => vec![Edit::RemoveEffect { device }],
            Self::Node(id) => node_edits(project, id)?,
            Self::Lane(id) => vec![Edit::RemoveLane { id }],
            Self::Section(id) => vec![Edit::RemoveSection { id }],
        })
    }

    /// What else would go or change, a line each, found by deleting it from a copy of the song.
    /// `None` when nothing would.
    pub(crate) fn losses(self, project: &Project) -> Result<Option<String>> {
        let after = project.edited(&self.edits(project)?)?;
        let itself = match self {
            Self::Rack(_) | Self::Section(_) => None,
            Self::Effect(_) => Some("effect"),
            Self::Node(_) => Some("node"),
            Self::Lane(_) => Some("lane"),
        };
        let lost = contents(project).into_iter().zip(contents(&after));
        let lost = lost.filter_map(|((what, before), (_, after))| {
            let count = before.saturating_sub(after + usize::from(itself == Some(what)));
            (count > 0).then(|| counted(count, what))
        });
        let mut lost: Vec<String> = lost.collect();
        if project.timing.launch != after.timing.launch {
            lost.push("cycle timing".into());
        }
        let mut parts = Vec::new();
        if !lost.is_empty() {
            parts.push(format!("Also removes {}.", lost.join(", ")));
        }
        parts.extend(changes(project, &after));
        Ok((!parts.is_empty()).then(|| parts.join("\n")))
    }

    /// The question to ask first.
    pub(crate) fn question(self, project: &Project) -> Result<String> {
        let mut question = format!("Delete {}?", self.subject(project)?);
        if let Self::Node(id) = self {
            match originals(project, id).len() {
                0 => {}
                1 => question.push_str(" What it replaced plays again."),
                places => {
                    let more = format!(" What it replaced plays again in {places} places.");
                    question.push_str(&more);
                }
            }
        }
        if let Some(losses) = self.losses(project)? {
            question = format!("{question}\n{losses}");
        }
        Ok(question)
    }
}

fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// What would sound different in the objects that stay, a sentence each.
fn changes(before: &Project, after: &Project) -> Vec<String> {
    let rerouted = after.racks.iter().filter(|rack| {
        let was = before.rack(rack.id);
        was.is_some_and(|was| was.out.output != rack.out.output)
    });
    let retriggered = after.racks.iter().chain([&after.master]).flat_map(|rack| {
        let was = before.rack_ref(rack.rack_ref());
        rack.modulators.iter().filter(move |now| {
            let mut was = was.into_iter().flat_map(|was| &was.modulators);
            now.trigger_lane.is_none()
                && was.any(|was| was.id == now.id && was.trigger_lane.is_some())
        })
    });
    let unanchored = placements(after).filter(|(id, context)| {
        context.is_follow()
            && placements(before)
                .any(|(was, context)| was == *id && matches!(context, ContextMode::Instance(_)))
    });
    let regrooved = after.all_effects().filter(|effect| {
        let was = before.device(effect.id);
        was.is_some_and(|(_, was)| own_groove(was).is_some() && own_groove(effect).is_none())
    });
    [
        (rerouted.count(), "rack", "will play through Master"),
        (retriggered.count(), "modulator", "will start on any note"),
        (
            unanchored.count(),
            "placement",
            "will follow the song's key and chords",
        ),
        (regrooved.count(), "filter", "will lose its groove"),
    ]
    .into_iter()
    .filter(|&(count, ..)| count > 0)
    .map(|(count, what, change)| format!("{} {change}.", counted(count, what)))
    .collect()
}

/// Every placement in the song, its sections and its visits, with where it takes its key and
/// chords from.
fn placements(project: &Project) -> impl Iterator<Item = (Id, ContextMode)> + '_ {
    let song = project.lanes.iter().flat_map(|lane| &lane.placements);
    let sheets = project.sheet_items().filter_map(|item| item.as_play());
    song.chain(sheets)
        .map(|placement| (placement.id, placement.context))
}

/// The song's own curve that a filter uses as its groove.
fn own_groove(effect: &EffectDevice) -> Option<Id> {
    match effect.kind {
        EffectKind::Filter(patch) => patch.env_node_id,
        _ => None,
    }
}

/// How much of each kind of work the song holds.
fn contents(project: &Project) -> [(&'static str, usize); 13] {
    let racks = || project.racks.iter().chain([&project.master]);
    let harmony = project.harmony.iter().count()
        + project
            .sections
            .iter()
            .map(|section| section.conductor.harmony)
            .chain(
                project
                    .instances
                    .iter()
                    .map(|visit| visit.conductor.harmony),
            )
            .flatten()
            .count();
    [
        ("lane", project.lanes.len()),
        (
            "placement",
            project
                .lanes
                .iter()
                .map(|lane| project.placements_on(lane))
                .sum(),
        ),
        (
            "launch slot",
            project.lanes.iter().map(|lane| lane.launch.len()).sum(),
        ),
        ("node", project.nodes.len()),
        ("effect", project.all_effects().count()),
        ("send", racks().map(|rack| rack.out.sends.len()).sum()),
        ("duck", project.ducks.len()),
        ("modulation", project.modulations.len()),
        (
            "modulator link",
            racks().map(|rack| rack.mod_links.len()).sum(),
        ),
        (
            "macro binding",
            project
                .macros
                .iter()
                .map(|control| control.bindings.len())
                .sum(),
        ),
        (
            "section value",
            project
                .sections
                .iter()
                .map(|section| section.values.len())
                .sum(),
        ),
        (
            "visit value",
            project
                .instances
                .iter()
                .map(|visit| visit.values.len())
                .sum(),
        ),
        ("harmony link", harmony),
    ]
}

/// Every place a section or visit plays a copy of a phrase: where, the phrase and the copy.
fn copies(project: &Project) -> impl Iterator<Item = (MaterialEditScope, Id, Id)> + '_ {
    let sections = project.sections.iter().flat_map(|section| {
        let scope = MaterialEditScope::SharedSection(section.id);
        section
            .node_overrides
            .iter()
            .map(move |&(of, copy)| (scope, of, copy))
    });
    let visits = project.instances.iter().flat_map(|visit| {
        let scope = MaterialEditScope::ThisVisit(visit.id);
        visit
            .node_overrides
            .iter()
            .map(move |&(of, copy)| (scope, of, copy))
    });
    sections.chain(visits)
}

/// What each section or visit plays again once `id` is deleted, where `id` is its own copy.
fn originals(project: &Project, id: Id) -> Vec<Id> {
    let gone = made_from(project, id);
    let replaced = copies(project).filter(|&(_, of, copy)| copy == id && !gone.contains(&of));
    replaced.map(|(_, of, _)| of).collect()
}

/// `root` and everything derived from it, sources first.
fn made_from(project: &Project, root: Id) -> Vec<Id> {
    let mut found = vec![root];
    let mut seen = HashSet::from([root]);
    let mut next = 0;
    while let Some(&source) = found.get(next) {
        next += 1;
        for node in &project.nodes {
            if node.body.sources().contains(&source) && seen.insert(node.id) {
                found.push(node.id);
            }
        }
    }
    found
}

fn node_edits(project: &Project, id: Id) -> Result<Vec<Edit>> {
    let gone = made_from(project, id);
    let set: HashSet<Id> = gone.iter().copied().collect();
    let is_gone = |node: Option<Id>| node.is_some_and(|node| set.contains(&node));
    // Sections and visits are written back whole, so their harmony goes before their placements.
    let mut edits = Vec::new();
    let curves = project.modulations.iter().filter(|m| set.contains(&m.node));
    edits.extend(curves.map(|m| Edit::RemoveModulation { id: m.id }));
    if is_gone(project.harmony) {
        edits.push(Edit::SetHarmony { node: None });
    }
    for section in &project.sections {
        if is_gone(section.conductor.harmony) {
            let mut section = section.clone();
            section.conductor.harmony = None;
            edits.push(Edit::PutSection { section });
        }
    }
    for instance in &project.instances {
        if is_gone(instance.conductor.harmony) {
            let mut instance = instance.clone();
            instance.conductor.harmony = None;
            edits.push(Edit::PutInstance { instance });
        }
    }
    let playing = project.placements_playing(|node| set.contains(&node));
    edits.extend(playing.into_iter().map(|id| Edit::RemovePlacement { id }));
    for lane in &project.lanes {
        let slots = lane.launch.iter().filter(|slot| set.contains(&slot.node));
        edits.extend(slots.map(|slot| Edit::DropLaunchable {
            lane: lane.id,
            node: slot.node,
        }));
    }
    for effect in project.all_effects() {
        if let EffectKind::Filter(mut patch) = effect.kind {
            if is_gone(patch.env_node_id) {
                patch.env_node_id = None;
                edits.push(Edit::UpdateEffect {
                    device: effect.id,
                    name: None,
                    bypassed: None,
                    kind: Some(EffectKind::Filter(patch)),
                });
            }
        }
    }
    if matches!(project.timing.launch, Boundary::Cycle { node } if set.contains(&node)) {
        let mut timing = project.timing;
        timing.launch = Boundary::Bar;
        edits.push(Edit::SetLiveTiming { timing });
    }
    for (scope, of, copy) in copies(project) {
        if set.contains(&copy) {
            edits.push(scope.override_edit(of, None)?);
        }
    }
    edits.extend(gone.iter().rev().map(|&id| Edit::RemoveNode { id }));
    Ok(edits)
}

impl App {
    /// Asks before deleting, and says what else would go.
    pub(crate) fn request_removal(&mut self, removal: Removal) -> Result<Outcome> {
        let question = removal.question(self.doc().project())?;
        self.set_status(question.replace('\n', " · "));
        self.open_confirm_overlay(ConfirmAction::Delete(removal));
        Ok(Outcome::default())
    }

    pub(crate) fn remove(&mut self, removal: Removal) -> Result<Outcome> {
        let before = self.doc().project().clone();
        let shown = self.detail();
        let label = format!("Deleted {}", removal.subject(&before)?);
        let out = self.commit_by_id(removal.edits(&before)?, label)?;
        self.select_after_removal(removal, &before, shown);
        self.normalize_focus();
        Ok(out)
    }

    /// Moves the selection off an object that is gone.
    fn select_after_removal(&mut self, removal: Removal, before: &Project, shown: Detail) {
        let (lane, rack) = (self.selected_lane(), self.selected_rack());
        let node = self.selected_node();
        let owners = self.owners();
        let (project, workspace) = (owners.doc.project(), owners.workspace);
        match removal {
            Removal::Rack(id) => {
                let gone = RackRef::Rack(id);
                if lane.is_some_and(|lane| project.lane(lane).is_none()) {
                    workspace.select_lane(project.lanes.first().map(|lane| lane.id));
                }
                let was_voice = before
                    .rack(id)
                    .is_some_and(|rack| rack.role() == RackRole::Voice);
                let voice = project.voice_racks().next().filter(|_| was_voice);
                let next = voice.map_or(RackRef::Master, |rack| RackRef::Rack(rack.id));
                let was_shown = match shown {
                    Detail::Rack(rack) => rack == gone,
                    Detail::Effect(effect) => before
                        .device(effect)
                        .is_some_and(|(owner, _)| owner == gone),
                    _ => false,
                };
                if was_shown || rack == gone {
                    workspace.select_rack(next);
                }
                if was_shown {
                    self.show_detail(Detail::Rack(next));
                }
            }
            Removal::Node(id) => {
                if node.is_some_and(|node| project.node(node).is_none()) {
                    match originals(before, id).first() {
                        Some(&original) => workspace.focus_material_replacement(original),
                        None => workspace.select_node(project.nodes.first().map(|node| node.id)),
                    }
                }
            }
            Removal::Lane(id) => {
                let row = before.lanes.iter().position(|lane| lane.id == id);
                workspace.bank_lane_at(project, row.unwrap_or(0));
                self.normalize_focus();
                self.select_at_cursor();
            }
            Removal::Effect(_) | Removal::Section(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Item, Modulation, Node, NodeBody, Placement, TransformOp};
    use cadence_core::mixer::RackModulator;
    use cadence_core::params::{ParamRef, VoiceSlotParam};

    fn example(name: &str) -> App {
        let path = format!("../../examples/{name}/project.json");
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        let bytes = std::fs::read(path).unwrap();
        let (project, _) = cadence_formats::project::parse_document_json(&bytes).unwrap();
        App::new_in_memory(project, "removal.json".into()).unwrap()
    }

    #[test]
    fn a_return_with_an_automated_send_can_be_deleted_and_brought_back() {
        let mut app = example("glass-cathedral");
        let into = |target: ParamRef| match target {
            ParamRef::Send { target, .. } => Some(target),
            _ => None,
        };
        let automated = &app.project().modulations;
        let id = automated.iter().find_map(|m| into(m.target)).unwrap();
        let before = app.project().clone();
        app.request_removal(Removal::Rack(id)).unwrap();
        let (_, question) = app.confirm_prompt().unwrap();
        assert!(question.contains("sends, 1 modulation"), "{question}");
        app.press_keys(["Enter"]).unwrap();
        assert!(app.project().rack(id).is_none(), "{}", app.status());
        let mut left = app.project().modulations.iter();
        assert!(left.all(|m| into(m.target) != Some(id)));
        app.apply(crate::Action::Undo).unwrap();
        assert_eq!(*app.project(), before);
    }

    #[test]
    fn deleting_a_section_says_how_many_placements_go_with_it() {
        let app = example("demo");
        let project = app.project();
        let build = project.sections.iter().find(|s| s.name == "Build").unwrap();
        let question = Removal::Section(build.id).question(project).unwrap();
        let first = "Delete section 'Build' (placed 2 times)?\nAlso removes";
        assert!(question.starts_with(first), "{question}");
        let visits = project.instances.iter().filter(|i| i.section == build.id);
        let written = build.items.len() + visits.map(|i| i.overrides.len()).sum::<usize>();
        assert!(question.contains(&format!("{written} placements")));
    }

    #[test]
    fn an_insert_nothing_depends_on_goes_without_a_question() {
        let app = example("demo");
        let project = app.project();
        let losses = |name: &str| {
            let effect = project.all_effects().find(|e| e.name == name).unwrap();
            Removal::Effect(effect.id).losses(project).unwrap()
        };
        assert_eq!(losses("Kick Sculpt"), None);
        let links = losses("Bass Drive").unwrap();
        assert!(links.contains("macro binding"), "{links}");
    }

    fn edit(app: &mut App, edits: Vec<Edit>) {
        app.apply(crate::Action::Transaction { edits }).unwrap();
    }

    fn named(project: &Project, name: &str) -> Id {
        let node = project
            .nodes
            .iter()
            .find(|node| node.display_name() == name);
        node.unwrap().id
    }

    /// Deletes `id` and checks that Undo brings the song back.
    fn deletes(app: &mut App, id: Id) {
        let before = app.project().clone();
        app.remove(Removal::Node(id)).unwrap();
        assert!(app.project().node(id).is_none());
        app.apply(crate::Action::Undo).unwrap();
        assert_eq!(*app.project(), before);
    }

    #[test]
    fn a_curve_can_be_deleted_where_a_section_reads_and_plays_it() {
        let mut app = example("demo");
        let harmony = named(app.project(), "Harmony");
        let id = app.project().max_id() + 1;
        let stage = Node::named(
            id,
            "Follows",
            NodeBody::Apply {
                op: TransformOp::Follow,
                main: named(app.project(), "Chord Cell"),
                side: vec![harmony],
                bypassed: false,
            },
        );
        let lane = app.project().lanes[0].id;
        let mut section = app.project().sections[0].clone();
        section.conductor.harmony = Some(harmony);
        let block = Placement::in_section(id + 1, id, 0, 16);
        section.items.push(Item::Play {
            lane,
            placement: block,
        });
        edit(
            &mut app,
            vec![Edit::PutNode { node: stage }, Edit::PutSection { section }],
        );
        deletes(&mut app, harmony);
    }

    #[test]
    fn a_curve_can_be_deleted_where_it_drives_the_placement_it_shapes() {
        let mut app = example("demo");
        let project = app.project();
        let (lane, id) = (project.lanes[0].id, project.max_id() + 1);
        let notes = named(project, "Chord Cell");
        let curve = Node::named(id, "Swell", project.node(105).unwrap().body.clone());
        let shaped = NodeBody::Apply {
            op: TransformOp::Shape,
            main: notes,
            side: vec![id],
            bypassed: false,
        };
        let start = i32::try_from(project.arrangement_steps()).unwrap() - 16;
        let modulation = Modulation {
            id: id + 3,
            name: "Swell".into(),
            target: ParamRef::Placement {
                placement: id + 2,
                slot: VoiceSlotParam::Dynamics,
            },
            node: id,
        };
        edit(
            &mut app,
            vec![
                Edit::PutNode { node: curve },
                Edit::PutNode {
                    node: Node::named(id + 1, "Shaped", shaped),
                },
                Edit::PutPlacement {
                    lane,
                    placement: Placement::new(id + 2, id + 1, start, 16),
                },
                Edit::PutModulation { modulation },
            ],
        );
        deletes(&mut app, id);
    }

    #[test]
    fn a_question_says_what_would_sound_different_elsewhere() {
        let mut app = example("demo");
        let lane = app.project().lanes[0].id;
        let mut modulator = RackModulator::lfo(1, "Wobble");
        modulator.trigger_lane = Some(lane);
        let rack = RackRef::Master;
        edit(&mut app, vec![Edit::AddRackModulator { rack, modulator }]);
        let question = Removal::Lane(lane).question(app.project()).unwrap();
        let change = "\n1 modulator will start on any note.";
        assert!(question.contains(change), "{question}");

        let groove = named(app.project(), "Gate Pulse");
        let question = Removal::Node(groove).question(app.project()).unwrap();
        let change = "\n1 filter will lose its groove.";
        assert!(question.contains(change), "{question}");
    }

    #[test]
    fn an_open_question_counts_what_enter_will_remove() {
        let mut app = example("demo");
        let lane = app.project().lanes[0].id;
        app.request_removal(Removal::Lane(lane)).unwrap();
        let (_, asked) = app.confirm_prompt().unwrap();
        let project = app.project();
        let (id, node) = (project.max_id() + 1, named(project, "Chord Cell"));
        let start = i32::try_from(project.arrangement_steps()).unwrap() - 16;
        let placement = Placement::new(id, node, start, 16);
        edit(&mut app, vec![Edit::PutPlacement { lane, placement }]);
        let (_, now) = app.confirm_prompt().unwrap();
        assert_ne!(now, asked);
        assert_eq!(now, Removal::Lane(lane).question(app.project()).unwrap());
    }

    #[test]
    fn deleting_an_insert_shown_in_another_tile_keeps_the_lens_in_use() {
        let mut app = example("demo");
        let effects = app.project().all_effects();
        let id = effects.last().unwrap().id;
        app.apply(crate::Action::SelectEffect { device: id })
            .unwrap();
        app.press_keys(["1"]).unwrap();
        let (tile, rack) = (app.layout().focus(), app.selected_rack());
        app.remove(Removal::Effect(id)).unwrap();
        assert_eq!((app.layout().focus(), app.selected_rack()), (tile, rack));
        assert!(
            app.status().starts_with("Deleted effect"),
            "{}",
            app.status()
        );
    }
}
