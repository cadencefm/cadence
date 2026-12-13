//! Resolve the focused lens to its musical subject and sound destination.
//! Step queries borrow the song without moving the cursor.
use super::{DeckKind, MaterialRackState, Selection, Target, Workspace};
use crate::editing::{step_voices_sorted_in_key, StepVoiceInfo};
use crate::{view::GraphTarget, BankPane, RackRef};
use crate::{Edit, EditScope, NodeBody, NodeType, NodeValue, NoteEvent, Project, StepCondition};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::{Block, ConductorAnchor, Id, Lane};
use std::borrow::Cow;

use crate::layout::{MaterialEditScope, MaterialOccurrence};

/// A missing placement must never turn a local gesture into a definition edit.
enum Binding {
    Definition,
    Placed { block: Block, step: u32 },
    Expired,
}

pub struct MaterialContext<'a> {
    project: &'a Project,
    selection: Selection,
    node: Option<Id>,
    song_step: u32,
    scope: EditScope,
    edit_scope: MaterialEditScope,
    binding: Binding,
}

impl MaterialOccurrence {
    /// Project::block also supports discovery at a section's first visit.
    /// An existing lens can only use its own visit and lane.
    pub(crate) fn block(self, project: &Project) -> Option<Block> {
        let block = project.block(self.placement, self.visit)?;
        let placement = block.as_play()?;
        if block.lane != self.lane
            || block
                .home
                .instance()
                .is_some_and(|owner| Some(owner.id) != self.visit)
            || self
                .visit
                .is_some_and(|visit| project.instance(visit).is_none())
            || i64::from(self.song_step) < i64::from(placement.start_step)
            || i64::from(self.song_step) >= i64::from(placement.end_step()?)
        {
            return None;
        }
        Some(block)
    }
}

impl Workspace {
    /// Resolve the destination from the initiating lens. A graph pick is
    /// needed only when the Graph lens owns focus.
    pub(crate) fn track_rack(
        &self,
        project: &Project,
        graph: impl FnOnce() -> Option<GraphTarget>,
    ) -> Option<RackRef> {
        let deck = self.layout.focused()?;
        let selection = self.selection();
        let selected_voice = || selection.voice_rack(project);
        let lane_voice = |id| project.lane(id).map(|lane| lane.rack);
        let node_voice = |node| {
            self.material_context_for(project, Some(node), EditScope::Definition, None)
                .destination()
                .ok()
                .flatten()
        };
        let rack = match deck.kind {
            DeckKind::Rack | DeckKind::Effect | DeckKind::Sample => match deck.target {
                Target::Rack(rack) => return project.rack_ref(rack).map(|_| rack),
                Target::Effect(id) => return project.device(id).map(|(owner, _)| owner),
                Target::Sample { rack, zone, module } => {
                    let m = project.voice_patch(rack)?.zone(zone)?.module(module)?;
                    matches!(m.kind, cadence_core::rack::ModuleKind::Sampler(_)).then_some(rack)
                }
                Target::Node(_) | Target::Orbit(_) | Target::Song => None,
            },
            DeckKind::Mixer => return Some(selection.rack()),
            DeckKind::Pattern => self.material_context(project).destination().ok()?,
            DeckKind::Bank if self.bank_pane() == BankPane::Material => selection
                .node()
                .and_then(node_voice)
                .or_else(selected_voice),
            DeckKind::Bank => deck
                .state
                .bank
                .current(project)
                .map(|slot| slot.rack)
                .or_else(selected_voice),
            DeckKind::Graph => match graph()? {
                GraphTarget::Rack(rack) => return project.rack_ref(rack).map(|_| rack),
                GraphTarget::Effect(id) => return project.device(id).map(|(owner, _)| owner),
                GraphTarget::Lane(id) => lane_voice(id),
                GraphTarget::Node(id) => node_voice(id),
                GraphTarget::Macro(_) => None,
            },
            DeckKind::Arrange
            | DeckKind::Orbit
            | DeckKind::Take
            | DeckKind::Macros
            | DeckKind::Midi
            | DeckKind::Output => selection
                .lane()
                .and_then(lane_voice)
                .or_else(selected_voice),
        }?;
        project.voice_rack(rack).map(|_| RackRef::Rack(rack))
    }

    /// A displayed destination may outlive its tile, visit or routing.
    pub(crate) fn is_sound_destination(
        &self,
        project: &Project,
        tile: crate::layout::TileId,
        lane: Id,
        rack: Id,
    ) -> bool {
        let Some(deck) = self.layout.deck(tile) else {
            return false;
        };
        let origin = match deck.kind {
            DeckKind::Arrange => deck.state.score.position.lane(),
            DeckKind::Pattern => {
                let Target::Node(node) = deck.target else {
                    return false;
                };
                let material = &deck.state.material;
                self.material_context_for(
                    project,
                    Some(node),
                    material.step_scope(),
                    Some(material),
                )
                .lane_id()
            }
            _ => None,
        };
        origin == Some(lane) && project.lane(lane).is_some_and(|l| l.rack == rack)
    }

    pub fn material_context<'a>(&self, project: &'a Project) -> MaterialContext<'a> {
        self.material_context_for(
            project,
            self.subject.node(),
            self.pattern_scope(),
            Some(self.material_state()),
        )
    }

    /// The same resolver serves the editor and each individual visible tile.
    pub(crate) fn material_context_for<'a>(
        &self,
        project: &'a Project,
        node: Option<Id>,
        scope: EditScope,
        material: Option<&MaterialRackState>,
    ) -> MaterialContext<'a> {
        let edit_scope = material.map(|m| m.edit_scope).unwrap_or_default();
        let binding = match (material.and_then(|m| m.occurrence), scope) {
            (Some(at), _) => at
                .block(project)
                .filter(|block| {
                    !matches!(scope, EditScope::Placement(id) if id != at.placement)
                        && block.as_play().is_some_and(|place| {
                            node.is_some_and(|id| {
                                project.contains_material(
                                    place.node,
                                    id,
                                    edit_scope.override_scope(),
                                )
                            })
                        })
                })
                .map_or(Binding::Expired, |block| Binding::Placed {
                    block,
                    step: at.song_step,
                }),
            (None, EditScope::Placement(id)) => self
                .arrange()
                .block(project, id)
                .filter(|block| block.as_play().is_some())
                .map_or(Binding::Expired, |block| Binding::Placed {
                    block,
                    step: self.arrange().step,
                }),
            (None, EditScope::Definition) => Binding::Definition,
        };
        MaterialContext {
            project,
            selection: self.selection(),
            node,
            song_step: self.arrange().step,
            scope,
            edit_scope,
            binding,
        }
    }
}

impl<'a> MaterialContext<'a> {
    /// A pinned tile keeps its own reader even when a different placement
    /// becomes the selected one. An expired occurrence cannot follow a sibling.
    pub fn playback_request(
        &self,
        clock: cadence_core::playback::PlaybackClock,
    ) -> Option<cadence_core::playback::PlaybackRequest> {
        use cadence_core::playback::{PlaybackRequest, PlaybackScope};
        self.check().ok()?;
        Some(PlaybackRequest {
            node: self.node?,
            scope: match self.scope {
                EditScope::Definition => PlaybackScope::Definition,
                EditScope::Placement(id) => PlaybackScope::Placement(id),
            },
            preferred_placement: self.available_placement(),
            clock,
        })
    }

    pub(crate) fn for_definition(&self, node: Id) -> Self {
        Self {
            node: Some(node),
            project: self.project,
            selection: self.selection,
            song_step: self.song_step,
            scope: EditScope::Definition,
            edit_scope: MaterialEditScope::SharedSource,
            binding: Binding::Definition,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            !matches!(self.binding, Binding::Expired),
            "Material occurrence changed. Reopen it from Score."
        );
        Ok(())
    }

    pub fn lane_id(&self) -> Option<Id> {
        match &self.binding {
            Binding::Placed { block, .. } => Some(block.lane),
            Binding::Definition | Binding::Expired => None,
        }
    }

    pub fn destination(&self) -> Result<Option<Id>> {
        self.check()?;
        let node = self.node.context("Select a Material Rack stage")?;
        self.project.node(node).context("Material stage missing")?;
        if let Some(lane) = self.lane_id() {
            let rack = self
                .project
                .lane(lane)
                .context("Placement lane missing")?
                .rack;
            self.project
                .voice_rack(rack)
                .context("Placement instrument missing")?;
            return Ok(Some(rack));
        }
        Ok(self.definition_rack(node))
    }

    pub(crate) fn kit(&self) -> Option<&'a cadence_core::rack::RackPatch> {
        self.destination()
            .ok()
            .flatten()
            .and_then(|id| self.project.voice_patch(id))
            .filter(|patch| patch.is_kit())
    }

    pub fn pitch_for_midi_at(&self, step: usize, midi: u8) -> crate::Pitch {
        if self.kit().is_some() {
            return crate::Pitch::Midi(midi);
        }
        let (root, scale) = self.key_at(step);
        crate::Pitch::from_midi_in_key(midi, root, scale)
    }

    /// Resolve clock and pitch from one reading of the held placement. Local
    /// exceptions address its span, sources address their own stage clocks.
    pub(crate) fn recording_note(
        &self,
        song_step: u64,
        live: &[(crate::ParamRef, f32)],
        midi: u8,
        attack_lane: Option<Id>,
    ) -> Result<(usize, crate::Pitch)> {
        self.check()?;
        let node = self.node.context("Select a note source")?;
        let project = self.project;
        let sheets = project.sheets();
        let lane = attack_lane.and_then(|id| project.lane(id));
        let (index, ctx, place) = if let Binding::Placed { block, .. } = &self.binding {
            let trace = project.trace_step_with_sheets(
                &sheets,
                block.lane,
                u32::try_from(song_step)?,
                live,
            )?;
            ensure!(
                trace.placement == Some(block.id())
                    && trace.sheet_instance == block.home.instance(),
                "The held placement is not playing at this step"
            );
            let place = block.as_play().context("Placement missing")?;
            let index = match self.scope {
                EditScope::Placement(_) => {
                    usize::try_from(i64::try_from(song_step)? - i64::from(block.start_step()))?
                }
                EditScope::Definition => self.source_recording_step(node, &trace)?,
            };
            (
                index,
                project.placement_context(place, block.home.instance(), song_step, live),
                Some(place),
            )
        } else {
            let index = project.editor_step(node, i64::try_from(song_step)?)?;
            let played = lane.and_then(|lane| sheets.at(lane.id, song_step));
            let placed = played
                .and_then(|read| Some((read.as_play()?, read.instance)))
                .filter(|(place, owner)| {
                    let anchor = project.conductor_owner(song_step, place.context, *owner);
                    project.contains_material(place.node, node, project.override_scope_for(anchor))
                });
            match placed {
                Some((place, owner)) => (
                    index,
                    project.placement_context(place, owner, song_step, live),
                    Some(place),
                ),
                None => {
                    let owner = project.conductor_at(song_step);
                    let inherits = project.inheritance_in(node, project.override_scope_for(owner));
                    (
                        index,
                        project.context_for(song_step, owner, inherits, live),
                        None,
                    )
                }
            }
        };
        let pitch = if self.kit().is_some() {
            crate::Pitch::Midi(midi)
        } else {
            project.recorded_pitch(&ctx, lane.zip(place), midi)?
        };
        Ok((index, pitch))
    }

    fn source_recording_step(
        &self,
        node: Id,
        trace: &cadence_core::material::StepTrace,
    ) -> Result<usize> {
        use cadence_core::material::NodeOverrideScope;
        let owns = match self.edit_scope {
            MaterialEditScope::ThisVisit(visit) => {
                trace.override_scope == Some(NodeOverrideScope::Instance(visit))
            }
            MaterialEditScope::SharedSection(section) => match trace.override_scope {
                Some(NodeOverrideScope::Section(id)) => section == id,
                Some(NodeOverrideScope::Instance(id)) => self
                    .project
                    .instance(id)
                    .is_some_and(|at| at.section == section),
                None => false,
            },
            MaterialEditScope::SharedSource => true,
            MaterialEditScope::PlacementLocal(_) => false,
        };
        ensure!(
            owns,
            "The recording step belongs to another section or visit"
        );
        ensure!(
            !trace.local_exception,
            "A local exception replaces the source at this step"
        );
        let mut steps = MaterialOccurrence::stage_readings(trace, node)
            .filter(|&(_, _, effective)| effective == node)
            .map(|(_, time, _)| self.project.editor_step(node, time));
        let first = steps
            .next()
            .context("The selected stage is not read at this step")??;
        for step in steps {
            ensure!(
                step? == first,
                "The selected stage is read at several different steps"
            );
        }
        Ok(first)
    }
    /// Only an unanchored definition can choose among multiple readers.
    fn definition_rack(&self, node: Id) -> Option<Id> {
        let project = self.project;
        let selection = self.selection;
        let selected = selection.voice_rack(project);
        let reads = |lane: &Lane| project.lane_nodes(lane).any(|n| n == node);
        let derives = |lane: &Lane| {
            project
                .lane_nodes(lane)
                .any(|n| project.derives_from(n, node))
        };
        if let Some(lane) = selection.lane().and_then(|id| project.lane(id)) {
            if reads(lane) || derives(lane) {
                return Some(lane.rack);
            }
        }
        // Direct readers precede derived readers. Within each group, prefer
        // the selected instrument and retain song order for the rest.
        fn preferred(
            project: &Project,
            selected: Option<Id>,
            reads: impl Fn(&Lane) -> bool,
        ) -> Option<Id> {
            project
                .lanes
                .iter()
                .filter(|lane| reads(lane))
                .min_by_key(|lane| Some(lane.rack) != selected)
                .map(|lane| lane.rack)
        }
        preferred(project, selected, reads)
            .or_else(|| preferred(project, selected, derives))
            .or(selected)
    }

    pub fn length(&self) -> usize {
        self.length_of(self.node, self.scope)
    }
    pub(crate) fn clamped_step(&self, step: usize) -> usize {
        step.min(self.length().saturating_sub(1))
    }

    pub(crate) fn placement(&self) -> Option<&cadence_core::material::Placement> {
        match &self.binding {
            Binding::Placed { block, .. } => block.as_play(),
            Binding::Definition | Binding::Expired => None,
        }
    }

    /// An unbound source may offer Local for the selected reader. A held
    /// placement never borrows a different reader when its own disappears.
    pub fn available_placement(&self) -> Option<Id> {
        if let Binding::Definition = self.binding {
            let node = self.node?;
            let id = self.selection.placement()?;
            let (_, place) = self.project.any_placement(id)?;
            self.project
                .contains_material(place.node, node, self.edit_scope.override_scope())
                .then_some(id)
        } else {
            self.placement().map(|place| place.id)
        }
    }

    fn block(&self, id: Id) -> Option<Cow<'_, Block>> {
        match &self.binding {
            Binding::Placed { block, .. } if block.id() == id => Some(Cow::Borrowed(block)),
            Binding::Expired => None,
            _ => super::score::block_at(self.project, self.selection.lane(), self.song_step, id)
                .map(Cow::Owned),
        }
    }
    pub(crate) fn length_of(&self, node: Option<Id>, scope: EditScope) -> usize {
        match scope {
            EditScope::Placement(id) => self
                .block(id)
                .and_then(|b| b.as_play().map(|p| p.length_steps as usize))
                .unwrap_or(1),
            EditScope::Definition => node
                .and_then(|id| self.project.editor_period(id).ok())
                .unwrap_or(1),
        }
    }
    pub fn value_at(&self, step: usize) -> Result<NodeValue> {
        self.value_of(self.node, self.scope, step)
    }

    pub(crate) fn following(
        &self,
        playback: &crate::Playback,
        observed: u64,
        cursor: usize,
        visible: usize,
    ) -> Result<(
        cadence_core::playback::PatternPlayback,
        cadence_core::follow::FollowPage,
    )> {
        let request = self
            .playback_request(playback.playback_clock(observed))
            .context("No material to follow")?;
        let projection = cadence_core::playback::pattern_playback_live(
            self.project,
            playback.document().flags(),
            playback.live_projection(observed),
            request,
        )?;
        let page = playback.follow().pattern_page_from_projection(
            request,
            &projection,
            cursor,
            visible,
        )?;
        Ok((projection, page))
    }

    pub fn value_of(&self, node: Option<Id>, scope: EditScope, step: usize) -> Result<NodeValue> {
        match scope {
            EditScope::Definition => {
                let id = node.context("Select a node")?;
                if matches!(
                    self.project.node(id).map(|n| &n.body),
                    Some(NodeBody::Notes { .. } | NodeBody::Variation { .. })
                ) {
                    let step_u32 = u32::try_from(step).context("Step is out of range")?;
                    return Ok(NodeValue::Notes(self.authored_notes_at(id, step_u32)?));
                }
                self.project.evaluate_node(id, step as i64)
            }
            EditScope::Placement(id) => {
                let block = self.block(id).context("Placement missing")?;
                let place = block.as_play().context("Placement missing")?;
                ensure!(
                    step < place.length_steps as usize,
                    "Step is outside this placement"
                );
                if let Some(local) = place.exceptions.iter().find(|o| o.step as usize == step) {
                    Ok(NodeValue::Notes(local.events.clone()))
                } else {
                    self.project.evaluate_node(
                        place.node,
                        place.pattern_time(i64::from(place.start_step) + step as i64),
                    )
                }
            }
        }
    }
    /// Resolve a conductor-scoped property (`key_for`, `time_signature_for`, etc.) active for the
    /// current editing scope, placement, or uniquely-referenced section.
    fn resolve_editing_conductor<T: PartialEq>(
        &self,
        step: usize,
        song_default: T,
        query: impl Fn(&'a Project, u64, ConductorAnchor) -> T,
    ) -> T {
        let project = self.project;
        match &self.binding {
            Binding::Placed {
                block,
                step: held_step,
            } => {
                let Some(place) = block.as_play() else {
                    return song_default;
                };
                let at = match self.scope {
                    EditScope::Definition => u64::from(*held_step),
                    EditScope::Placement(_) => {
                        (i64::from(place.start_step) + step as i64).max(0) as u64
                    }
                };
                let owner = project.conductor_owner(at, place.context, block.home.instance());
                return query(project, at, owner);
            }
            Binding::Expired => return song_default,
            Binding::Definition => {}
        }
        if let Some(node_id) = self.node {
            if let Some(block) = self.available_placement().and_then(|id| self.block(id)) {
                let Some(place) = block.as_play() else {
                    return song_default;
                };
                let local = step.min(place.length_steps.saturating_sub(1) as usize);
                let at = (i64::from(place.start_step) + local as i64).max(0) as u64;
                let owner = project.conductor_owner(at, place.context, block.home.instance());
                return query(project, at, owner);
            }
            let sheets = project.sheets();
            let mut common: Option<T> = None;
            for lane in &project.lanes {
                for played in sheets.lane(lane.id) {
                    let Some(pl) = played.as_play() else {
                        continue;
                    };
                    if !project.contains_material(
                        pl.node,
                        node_id,
                        self.edit_scope.override_scope(),
                    ) {
                        continue;
                    }
                    let song_step = u64::from(played.from);
                    let owner = project.conductor_owner(song_step, pl.context, played.instance);
                    let val = query(project, song_step, owner);
                    match &common {
                        None => common = Some(val),
                        Some(prev) if *prev == val => {}
                        Some(_) => return song_default,
                    }
                }
            }
            if let Some(val) = common {
                return val;
            }
        }
        song_default
    }

    /// A held definition has one inspection clock. With no selected use,
    /// compare all readers once for the whole view, including its monitors.
    pub(crate) fn step_keys(&self) -> impl Fn(usize) -> (u8, &'a [i8]) + '_ {
        let varies = match self.binding {
            Binding::Placed { .. } => matches!(self.scope, EditScope::Placement(_)),
            Binding::Definition => self.available_placement().is_some(),
            Binding::Expired => false,
        };
        let common = (!varies).then(|| self.key_at(0));
        move |step| common.unwrap_or_else(|| self.key_at(step))
    }

    /// Resolve the musical key `(root_midi, scale)` active for the current editing scope,
    /// placement, or section via `project.key_for(song_step, owner)`.
    pub fn key_at(&self, step: usize) -> (u8, &'a [i8]) {
        let project = self.project;
        self.resolve_editing_conductor(
            step,
            (project.root_midi, project.scale.as_slice()),
            Project::key_for,
        )
    }

    /// Resolve the time signature active for the current editing scope, placement, or section
    /// via `project.time_signature_for(song_step, owner)`.
    pub fn meter_at(&self, step: usize) -> cadence_core::music::TimeSignature {
        let project = self.project;
        self.resolve_editing_conductor(step, project.time_signature, Project::time_signature_for)
    }

    pub(crate) fn edits_for_notes_at_step(
        &self,
        step: usize,
        mut events: Vec<NoteEvent>,
    ) -> Result<Edit> {
        self.check()?;
        let step_u32 = u32::try_from(step).context("Step is out of range")?;
        for ev in &mut events {
            ev.step = step_u32;
        }
        match self.scope {
            EditScope::Definition => {
                let id = self.node.context("Select a node")?;
                match self.project.node(id).map(|n| &n.body) {
                    Some(NodeBody::Notes { .. }) => Ok(Edit::SetNote {
                        node: id,
                        step: step_u32,
                        events,
                    }),
                    Some(NodeBody::Variation { .. }) => Ok(Edit::SetVariationStep {
                        node: id,
                        step: step_u32,
                        events: Some(events),
                    }),
                    _ => bail!(
                        "Derived material is a preview: open a source, vary this node, open local occurrence, or freeze"
                    ),
                }
            }
            EditScope::Placement(placement) => {
                // One-off placement exception; source conditions were already evaluated at its clock.
                for ev in &mut events {
                    ev.condition = StepCondition::ALWAYS;
                }
                Ok(Edit::SetException {
                    placement,
                    step: step_u32,
                    events: Some(events),
                })
            }
        }
    }

    pub(crate) fn authored_notes_at(&self, mut node_id: Id, step: u32) -> Result<Vec<NoteEvent>> {
        let mut seen = Vec::new();
        while !seen.contains(&node_id) {
            seen.push(node_id);
            match self.project.node(node_id).map(|n| &n.body) {
                Some(NodeBody::Notes {
                    length_steps,
                    events,
                }) => {
                    let wrapped = step % (*length_steps).max(1);
                    return Ok(events
                        .iter()
                        .filter(|ev| ev.step == wrapped)
                        .cloned()
                        .collect());
                }
                Some(NodeBody::Variation { base, changes }) => {
                    let len = self.project.node_period(node_id)?.max(1);
                    let wrapped = (u64::from(step) % len) as u32;
                    if let Some(change) = changes.iter().find(|c| c.step == wrapped) {
                        return Ok(change.events.clone());
                    }
                    node_id = *base;
                }
                _ => {
                    return match self.project.evaluate_node(node_id, i64::from(step))? {
                        NodeValue::Notes(events) => Ok(events),
                        _ => bail!("Select note material"),
                    };
                }
            }
        }
        bail!("Cyclic variation chain")
    }

    pub fn notes_at(&self, step: usize) -> Result<Vec<NoteEvent>> {
        self.check()?;
        match self.value_of(self.node, self.scope, step)? {
            NodeValue::Notes(events) => Ok(events),
            _ => bail!("Select note material"),
        }
    }

    pub(crate) fn voices_at(&self, step: usize) -> Vec<StepVoiceInfo> {
        self.checked_voices_at(step).unwrap_or_default()
    }

    pub(crate) fn checked_voices_at(&self, step: usize) -> Result<Vec<StepVoiceInfo>> {
        let events = self.notes_at(step)?;
        let (root, scale) = self.key_at(step);
        Ok(step_voices_sorted_in_key(root, scale, &events))
    }

    pub fn can_edit_current_node_notes(&self) -> bool {
        let Some(id) = self.node.filter(|_| self.check().is_ok()) else {
            return false;
        };
        match self.scope {
            EditScope::Definition => self.project.node(id).is_some_and(|n| {
                matches!(n.body, NodeBody::Notes { .. } | NodeBody::Variation { .. })
            }),
            EditScope::Placement(_) => self
                .project
                .node_type(id)
                .is_ok_and(|nt| nt == NodeType::Notes),
        }
    }
}
