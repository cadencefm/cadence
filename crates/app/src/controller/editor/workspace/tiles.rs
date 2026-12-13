//! Workspace commands coordinate tile transitions with selection, feedback and musical focus.
//! Callers may inspect the layout through App::layout. Only this subsystem edits the live tree.
use super::Workspace as TileWorkspace;
use crate::layout::{
    Deck, DeckKind, Layout, MaterialEditScope, MaterialOccurrence, SplitAxis, Target, TileId,
    WorkspacePreset,
};
use crate::pointer::WorkspaceOp;
use crate::*;
use std::collections::BTreeSet;

/// Maximum number of breadcrumb entries projected into the UI trail bar.
const MAX_TRAIL_CRUMBS: usize = 6;

/// A complete layout that has passed the output monitor and capacity checks.
pub(crate) struct ConfiguredLayout {
    layout: Layout,
    preset: Option<WorkspacePreset>,
}

impl DeckKind {
    /// Resolve the same subject when opening a lens and when following a selection.
    /// A missing subject leaves an existing lens alone. A new lens starts on the song.
    fn follow_target(
        self,
        selection: super::Selection,
        visit: impl FnOnce() -> Option<Id>,
        sampler: impl FnOnce() -> Option<(Id, u16, u16)>,
    ) -> Option<Target> {
        match self {
            Self::Pattern => selection.node().map(Target::Node),
            Self::Rack | Self::Mixer => Some(Target::Rack(selection.rack())),
            Self::Orbit => Some(Target::Orbit(visit())),
            Self::Sample => {
                sampler().map(|(rack, zone, module)| Target::Sample { rack, zone, module })
            }
            Self::Arrange
            | Self::Bank
            | Self::Output
            | Self::Take
            | Self::Graph
            | Self::Midi
            | Self::Macros
            | Self::Effect => None,
        }
    }

    fn canvas(self) -> Option<Workspace> {
        match self {
            Self::Arrange => Some(Workspace::Arrange),
            Self::Pattern => Some(Workspace::Pattern),
            Self::Mixer => Some(Workspace::Mixer),
            Self::Bank
            | Self::Orbit
            | Self::Sample
            | Self::Output
            | Self::Take
            | Self::Graph
            | Self::Midi
            | Self::Macros
            | Self::Rack
            | Self::Effect => None,
        }
    }
}

/// A named visit always records a return point once the destination exists.
pub(in crate::controller) enum Visit {
    Section {
        id: Id,
        focus: bool,
    },
    Sample {
        key: cadence_core::rack::ModuleSampleKey,
        frames: usize,
    },
    Zone {
        rack: Id,
        zone: u16,
        tab: Option<RackTab>,
    },
    Take,
    Stage {
        tile: TileId,
        node: Id,
        step: Option<usize>,
        promote_output: bool,
    },
    NewMaterial {
        node: Id,
        tile: Option<TileId>,
    },
    Node(Id),
    Rack(RackRef),
    Effect(Id),
    LaneRack(Id),
    ScoreLane(Id),
    ScoreBlock {
        lane: Id,
        placement: Id,
        step: u32,
    },
    FilterSource(Id),
    Macro {
        index: u8,
        binding: Option<usize>,
    },
    Placement(super::PlacementVisit),
    LocalScope(Option<Id>),
    EventMaterial {
        key: EventKey,
        source: Option<usize>,
    },
}

pub(in crate::controller) struct SampleFocus {
    pub(in crate::controller) key: cadence_core::rack::ModuleSampleKey,
    pub(in crate::controller) frames: usize,
    pub(in crate::controller) trigger: Option<SampleTrigger>,
}

pub(in crate::controller) struct SampleTrigger {
    pub(in crate::controller) node: Id,
    pub(in crate::controller) lane: Id,
    pub(in crate::controller) placement: Option<Id>,
}

/// A scoped write may redirect the material first and then select a range within it.
pub(in crate::controller) struct EditResult {
    pub(in crate::controller) binding: Option<MaterialBinding>,
    pub(in crate::controller) focus: Option<EditFocus>,
}

pub(in crate::controller) enum MaterialBinding {
    Fork(Id),
    Replacement(Id),
}

/// Follow a successful edit only after the edited project has been installed.
pub(in crate::controller) enum EditFocus {
    Sample(SampleFocus),
    Kit {
        rack: Id,
        zone: u16,
        trigger: Option<SampleTrigger>,
    },
    Processed {
        key: cadence_core::rack::ModuleSampleKey,
        frames: usize,
        reset: bool,
    },
    Slice {
        target: cadence_core::rack::ModuleSampleKey,
        frame: usize,
        frames: usize,
    },
    ClearMaterial,
    Phrase {
        tick: u32,
        midi: Option<u8>,
    },
    Step(usize),
    Voice {
        step: usize,
        voice: usize,
        grouped: bool,
    },
    ClearPlacements,
    Steps(usize, usize),
    Notes {
        notes: BTreeSet<(usize, u8)>,
        steps: (usize, usize),
    },
    Placements {
        ids: Option<BTreeSet<Id>>,
        steps: (u32, u32),
        first: (Id, Id, u32),
    },
    Visit(Visit),
    Rack(RackEdit),
    Chain(ChainEdit),
    Score,
    Reselect,
    Position {
        placement: Id,
        step: u32,
    },
    Own(Id),
    RevealShared {
        lane: Id,
        start: u32,
        instance: Id,
    },
    Launch(Id),
    BankPart {
        lane: Id,
        node: Id,
    },
    Form(u32),
    LaneRow(Id, usize),
    NewLane(Id),
    LibraryNode(Id),
    MacroBinding {
        index: u8,
        position: usize,
    },
}

pub(in crate::controller) enum ChainEdit {
    Wrap(ChainSite, Id),
    Unwrap {
        stage: Id,
        input: Id,
    },
    Reorder {
        consumer: ChainSite,
        before: Id,
        after: Id,
    },
}

pub(in crate::controller) enum RackEdit {
    Created(Id),
    Patch(Id),
    AddedEffect(RackRef, Id),
    MovedEffect { rack: RackRef, device: Id },
    AddedModulator(RackRef, u16),
    Module(Id, u16, u16),
    Cable(Id, u16, u16),
    ResetControls(Id),
    Zone(Id, usize),
}

impl TileWorkspace {
    pub(in crate::controller::editor) fn accept_edit(
        &mut self,
        document: &Document,
        previous: Option<&Project>,
        result: EditResult,
    ) -> Option<Visit> {
        let project = document.project();
        if previous.is_none() && result.focus.is_none() && result.binding.is_none() {
            return None;
        }
        let detail = self.detail();
        let old_node = self.selection().node();
        let previous_project = previous.unwrap_or(project);
        let removed = match detail {
            Detail::Effect(id) if project.device(id).is_none() => {
                previous_project.device(id).map(|(rack, _)| rack)
            }
            Detail::Rack(rack) if project.rack_ref(rack).is_none() => Some(rack),
            _ => None,
        };
        let selection = matches!(&result.focus, Some(EditFocus::Voice { grouped: true, .. }))
            .then(|| self.pattern_selection().clone());
        if previous.is_some() {
            self.repair_focus(document);
        }
        let previous = previous_project;
        match result.binding {
            Some(MaterialBinding::Fork(node)) => self.select_node(Some(node)),
            Some(MaterialBinding::Replacement(node)) => self.focus_material_replacement(node),
            None => {}
        }
        match result.focus {
            Some(EditFocus::Step(step)) => {
                self.move_material_cursor(project, step, self.pattern_state().position.voice())
            }
            Some(EditFocus::Voice { step, voice, .. }) => {
                self.move_material_cursor(project, step, voice);
                if let Some(selection) = selection {
                    self.retain_drag_selection(selection);
                }
            }
            Some(EditFocus::Phrase { tick, midi }) => {
                self.advance_phrase(project, tick, midi);
            }
            Some(EditFocus::ClearMaterial) => {
                self.clear_pattern_selection();
                let cursor = &self.pattern_state().position;
                self.move_material_cursor(project, cursor.step(), cursor.voice());
            }
            Some(EditFocus::ClearPlacements) => {
                self.clear_score_range();
                self.select_at_cursor(project);
            }
            Some(EditFocus::Notes { notes, steps }) => {
                self.select_written_notes(project, notes, steps, None)
            }
            Some(EditFocus::Steps(start, end)) => {
                self.select_material_range(project, super::MaterialRange::Steps(start, end));
            }
            Some(EditFocus::Placements { ids, steps, first }) => {
                self.focus_written_range(project, ids, steps, first);
            }
            Some(EditFocus::Visit(visit)) => return Some(visit),
            Some(EditFocus::Processed { key, frames, reset }) => {
                if self.sample_target_at(project, None)
                    == Some((key.rack_id, key.zone_id, key.module_id))
                {
                    if reset {
                        self.restart_sample();
                    } else {
                        self.reconcile_sample_length(frames);
                    }
                }
            }
            Some(EditFocus::Slice {
                target,
                frame,
                frames,
            }) => {
                if self.sample_target_at(project, None)
                    == Some((target.rack_id, target.zone_id, target.module_id))
                {
                    self.seek_sample(frame, frames);
                }
            }
            Some(EditFocus::Kit {
                rack,
                zone,
                trigger,
            }) => {
                if let Some(SampleTrigger {
                    lane,
                    node,
                    placement: Some(placement),
                }) = trigger
                {
                    self.focus_block(lane, placement, Some(node));
                }
                return Some(Visit::Zone {
                    rack,
                    zone,
                    tab: Some(RackTab::Zones),
                });
            }
            Some(EditFocus::Sample(sample)) => {
                if let Some(trigger) = sample.trigger {
                    self.select_node(Some(trigger.node));
                    self.select_lane(Some(trigger.lane));
                    self.select_placement(trigger.placement);
                }
                return Some(if self.sample_deck_focused() {
                    Visit::Sample {
                        key: sample.key,
                        frames: sample.frames,
                    }
                } else {
                    Visit::Zone {
                        rack: sample.key.rack_id,
                        zone: sample.key.zone_id,
                        tab: None,
                    }
                });
            }
            Some(EditFocus::Score)
                if self.arrange_canvas_focused() && self.selection().lane().is_some() =>
            {
                self.select_at_cursor(project)
            }
            Some(EditFocus::Score) => {}
            Some(EditFocus::Reselect) => self.select_at_cursor(project),
            Some(EditFocus::Position { placement, step }) => {
                if self.focus_score_block(project, placement, step).is_err() {
                    self.select_at_cursor(project);
                }
            }
            Some(EditFocus::Own(id)) => self.select_score_item(project, Some(id)),
            Some(EditFocus::RevealShared {
                lane,
                start,
                instance,
            }) => {
                let revealed = project
                    .sheets()
                    .lane(lane)
                    .iter()
                    .find(|played| {
                        played.from <= start
                            && start < played.until
                            && played.instance.is_some_and(|at| at.id == instance)
                    })
                    .map(cadence_core::material::Played::id);
                self.select_score_item(project, revealed);
            }
            Some(EditFocus::Form(step)) => {
                self.set_score_cursor(project, None, step);
                self.reveal_form();
            }
            Some(EditFocus::BankPart { lane, node }) => {
                self.focus_bank_slot(project, super::BankTarget::Added { lane, node });
            }
            Some(EditFocus::Launch(lane)) => self.select_lane(Some(lane)),
            Some(EditFocus::LibraryNode(node)) => self.select_node(Some(node)),
            Some(EditFocus::NewLane(id)) => {
                if let Some(lane) = project.lane(id) {
                    let rack = RackRef::Rack(lane.rack);
                    self.select_lane(Some(id));
                    self.select_rack(rack);
                    self.select_placement(None);
                    if previous.voice_racks().next().is_none() {
                        self.promote_created_rack(rack);
                    }
                }
            }
            Some(EditFocus::LaneRow(lane, fallback)) => {
                let position = project.lanes.iter().position(|l| l.id == lane);
                self.bank_lane_at(project, position.unwrap_or(fallback));
                if position.is_none() {
                    self.select_at_cursor(project);
                }
            }
            Some(EditFocus::Chain(edit)) => {
                self.follow_chain_edit(project, previous, old_node, edit)
            }
            Some(EditFocus::MacroBinding { index, position }) => {
                if self.focused_deck_kind() == Some(DeckKind::Macros)
                    && self.macros().slot() == index
                {
                    self.focus_macro(project, index.into(), Some(position));
                }
            }
            Some(EditFocus::Rack(edit)) => {
                return self.accept_rack_edit(project, previous, detail, edit)
            }
            None => {}
        }
        self.follow_selection(project);
        removed.map(|rack| {
            let next = if project.rack_ref(rack).is_some() {
                rack
            } else if previous.rack_ref(rack).is_some_and(|r| r.role().is_voice()) {
                project
                    .voice_racks()
                    .next()
                    .map_or(RackRef::Master, Rack::rack_ref)
            } else {
                RackRef::Master
            };
            Visit::Rack(next)
        })
    }

    fn select_score_item(&mut self, project: &Project, id: Option<Id>) {
        self.select_placement(id);
        if let Some(id) = id {
            self.set_score_inline(ScoreInlineFocus::Placement(id));
        }
        self.select_at_cursor(project);
    }

    pub(in crate::controller::editor) fn open_score(&mut self, inspecting: bool) -> Result<()> {
        let origin = self
            .layout
            .find_kind(DeckKind::Arrange)
            .is_none()
            .then(|| self.navigation(inspecting));
        self.show_lens(Deck::song(DeckKind::Arrange))?;
        if let Some(origin) = origin {
            self.push_navigation(origin);
        }
        self.suppress_cross_deck_hover();
        Ok(())
    }

    fn follow_chain_edit(
        &mut self,
        project: &Project,
        previous: &Project,
        old: Option<Id>,
        edit: ChainEdit,
    ) {
        use crate::view::CompositionTarget;
        let graph = self.focused_deck_kind() == Some(DeckKind::Graph)
            && self.graph().mode() == GraphMode::Composition;
        let target = match edit {
            ChainEdit::Wrap(site, id) => {
                if matches!(site, ChainSite::Placement(_) | ChainSite::Launch { .. }) {
                    self.select_node(Some(id));
                }
                Some(CompositionTarget::Node(id))
            }
            ChainEdit::Unwrap { stage, input } => {
                if old == Some(stage) {
                    self.select_node(Some(input));
                }

                if graph {
                    self.selected_composition_target(previous)
                        .map(|target| match target {
                            CompositionTarget::Node(id) if id == stage => {
                                CompositionTarget::Node(input)
                            }
                            other => other,
                        })
                } else {
                    None
                }
            }
            ChainEdit::Reorder {
                consumer,
                before,
                after,
            } => {
                if matches!(consumer, ChainSite::Placement(_) | ChainSite::Launch { .. })
                    && old == Some(before)
                {
                    self.select_node(Some(after));
                }
                None
            }
        };
        if let Some(target) = target.filter(|_| graph) {
            self.reveal_composition_target(project, target);
        }
    }

    fn accept_rack_edit(
        &mut self,
        project: &Project,
        previous: &Project,
        detail: Detail,
        edit: RackEdit,
    ) -> Option<Visit> {
        match edit {
            RackEdit::Created(id) => {
                if previous.voice_racks().next().is_none() && project.voice_rack(id).is_some() {
                    self.promote_created_rack(RackRef::Rack(id));
                }
                return Some(Visit::Rack(RackRef::Rack(id)));
            }
            RackEdit::Patch(rack) => self.focus_loaded_patch(project, rack),
            RackEdit::MovedEffect { rack, device } => {
                if self.mixer_canvas_focused() && self.selection().rack() == rack {
                    if let Some(slot) = project
                        .rack_chain(rack)
                        .and_then(|chain| chain.iter().position(|item| item.id == device))
                    {
                        self.select_mixer_slot(project, MixerSlot::Insert(slot));
                    }
                }
                if detail == Detail::Effect(device) {
                    self.select_rack(rack);
                }
            }
            RackEdit::AddedEffect(rack, device) => {
                if detail != Detail::Rack(rack) {
                    return Some(Visit::Effect(device));
                }
                self.select_rack(rack);
                self.select_rack_chain_stage(project, rack, RackChainFocus::Effect(device));
            }
            RackEdit::AddedModulator(rack, id) => {
                if detail == Detail::Rack(rack) {
                    self.select_rack_chain_stage(project, rack, RackChainFocus::Modulator(id));
                }
            }
            RackEdit::Module(rack, zone, module) => {
                self.reveal_added_module(project, rack, zone, module)
            }
            RackEdit::Cable(rack, zone, cable) => {
                self.select_patchbay_cable(project, rack, zone, cable);
            }
            RackEdit::ResetControls(rack) => self.reset_rack_controls(rack),
            RackEdit::Zone(rack, index) => {
                self.select_zone(project, rack, super::ZoneChoice::Index(index), None);
            }
        }
        None
    }
}

pub(in crate::controller) struct Visited {
    pub(in crate::controller) cursor: super::CursorEffect,
    pub(in crate::controller) message: Option<String>,
}

impl TileWorkspace {
    /// Validate and admit a lens before changing its selection. A stale hit
    /// leaves the current subject, its history and the transport alone.
    pub(in crate::controller::editor) fn visit(
        &mut self,
        document: &Document,
        destination: Visit,
        live: &[(ParamRef, f32)],
        inspecting: bool,
    ) -> Result<Option<Visited>> {
        let project = document.project();
        use super::CursorEffect::{LeaveFollow, Moved};
        let origin = self.navigation(inspecting);
        let (cursor, message) = match destination {
            Visit::Section { id, focus } => {
                let current = self.layout.focus();
                let placed = document.resolve_placed_section_for_id(id);
                let section = placed.as_ref().map_or(id, |visit| visit.section);
                project.section(section).context("Section missing")?;
                let target = placed.as_ref().map(|visit| visit.instance);
                self.show_lens(Deck::new(DeckKind::Orbit, Target::Orbit(target)))?;
                if let Some(visit) = &placed {
                    self.set_score_cursor(project, None, visit.start_step);
                }
                self.set_score_inline(ScoreInlineFocus::Section(section));
                if !focus {
                    self.layout.set_focus(current);
                }
                let message = placed.as_ref().map(|visit| {
                    let instances = project.instances_of(section);
                    let bar = project
                        .bar_map()
                        .bar_at_step(u64::from(visit.start_step))
                        .bar
                        + 1;
                    let pass = instances
                        .iter()
                        .position(|i| i.id == visit.instance)
                        .filter(|_| instances.len() > 1)
                        .map_or_else(String::new, |i| {
                            format!(" pass {}/{}", i + 1, instances.len())
                        });
                    format!("Section '{}'{} · bar {bar}", visit.name, pass)
                });
                (if placed.is_some() { LeaveFollow } else { Moved }, message)
            }
            Visit::Take => {
                self.show_lens(Deck::song(DeckKind::Take))?;
                (Moved, None)
            }
            Visit::Stage {
                tile,
                node,
                step,
                promote_output,
            } => {
                self.inspect_stage(project, tile, node, step, promote_output, live)?;
                self.clear_material_query();
                let message = project
                    .node(node)
                    .map(|source| format!("Material → {}", source.display_name()));
                (LeaveFollow, message)
            }
            Visit::NewMaterial {
                node,
                tile: Some(tile),
            } => {
                self.inspect_stage(project, tile, node, None, true, &[])?;
                self.detach_material(Some(tile), node)?;
                self.clear_material_query();
                (LeaveFollow, None)
            }
            Visit::Node(id)
            | Visit::NewMaterial {
                node: id,
                tile: None,
            } => {
                project.node(id).context("Node missing")?;
                self.show_lens(Deck::new(DeckKind::Pattern, Target::Node(id)))?;
                self.select_library_material(Some(id));
                self.clear_material_query();
                (LeaveFollow, None)
            }
            Visit::Sample { key, frames } => {
                let sampler = param_ops::sampler_module(project, key)
                    .context("Target module is not a Sampler")?;
                let (rack, zone, module) = (key.rack_id, key.zone_id, key.module_id);
                self.show_lens(Deck::new(
                    DeckKind::Sample,
                    Target::Sample { rack, zone, module },
                ))?;
                self.select_rack(RackRef::Rack(rack));
                self.select_zone(project, rack, super::ZoneChoice::Id(zone), None);
                self.open_sample((rack, zone, module), frames, sampler.sample_start);
                (Moved, None)
            }
            Visit::Zone { rack, zone, tab } => {
                project
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .context("Rack zone missing")?;
                let target = RackRef::Rack(rack);
                self.show_lens(Deck::new(DeckKind::Rack, Target::Rack(target)))?;
                self.select_rack(target);
                self.select_zone(project, rack, super::ZoneChoice::Id(zone), tab);
                self.select_rack_chain_stage(project, target, RackChainFocus::Overview);
                self.reset_control_cursor();
                (Moved, None)
            }
            Visit::Rack(rack) => {
                let owner = project.rack_ref(rack).context("Rack missing")?;
                let previous = match self.detail() {
                    Detail::Rack(active) => active,
                    _ => self.selection().rack(),
                };
                self.show_lens(Deck::new(DeckKind::Rack, Target::Rack(rack)))?;
                self.select_rack(rack);
                self.select_rack_chain_stage(project, rack, RackChainFocus::Overview);
                if previous != rack {
                    self.reset_control_cursor();
                }
                let role = owner.role();
                let message = if role.is_voice() {
                    format!("Rack '{}'", owner.name)
                } else {
                    format!("{} Rack '{}'", role.label(), owner.name)
                };
                (Moved, Some(message))
            }
            Visit::ScoreBlock {
                lane,
                placement,
                step,
            } => {
                ensure!(
                    self.score_hit(project, lane, placement, step),
                    "Placement no longer available"
                );
                self.show_lens(Deck::song(DeckKind::Arrange))?;
                self.pick_placement(project, lane, placement, step);
                (
                    LeaveFollow,
                    Some(format!("Jumped to placement at step {}", step + 1)),
                )
            }
            Visit::Effect(id) | Visit::FilterSource(id) => {
                let (rack, effect) = project.device(id).context("Effect missing")?;
                self.show_lens(Deck::new(DeckKind::Effect, Target::Effect(id)))?;
                self.select_rack(rack);
                self.reset_control_cursor();
                (Moved, Some(format!("Effect '{}'", effect.name)))
            }
            Visit::LaneRack(id) => {
                let lane = project.lane(id).context("Lane missing")?;
                let owner = project.rack(lane.rack).context("Rack missing")?;
                let rack = RackRef::Rack(lane.rack);
                self.show_lens(Deck::new(DeckKind::Rack, Target::Rack(rack)))?;
                self.select_lane(Some(id));
                self.select_rack(rack);
                if let Some(node) = lane
                    .launch
                    .first()
                    .map(|l| l.node)
                    .or_else(|| lane.placements.first().map(|p| p.node))
                {
                    self.select_node(Some(node));
                }
                self.set_score_inline(crate::layout::ScoreInlineFocus::Lane(id));
                self.reset_control_cursor();
                (
                    LeaveFollow,
                    Some(format!(
                        "Lane '{}' · Sound Rack '{}'",
                        lane.name, owner.name
                    )),
                )
            }
            Visit::ScoreLane(id) => {
                project.lane(id).context("Lane missing")?;
                self.show_lens(Deck::song(DeckKind::Arrange))?;
                self.select_lane(Some(id));
                self.select_at_cursor(project);
                (Moved, None)
            }
            Visit::Macro { index, binding } => {
                self.show_lens(Deck::song(DeckKind::Macros))?;
                self.focus_macro(project, index.into(), binding);
                (Moved, None)
            }
            Visit::Placement(visit) => {
                let Some(home) = self.visit_placement(project, visit)? else {
                    return Ok(None);
                };
                (LeaveFollow, document.block_reach(home))
            }
            Visit::EventMaterial { key, source } => {
                ensure!(
                    inspecting && self.arrange().event == Some(key),
                    "Selected event changed"
                );
                let inspection = self.inspect_arrangement_key(document, key)?;
                let note = &inspection.note;
                let source = source
                    .map(|index| {
                        inspection
                            .sources
                            .get(index)
                            .context("Source no longer available")
                    })
                    .transpose()?;
                let (at, output, cursor) =
                    Self::score_material_at(project, note.lane, key.song_step)
                        .filter(|(at, _, _)| at.placement == key.placement)
                        .context("Placement is no longer audible here")?;
                self.inspect_placement(at, output, cursor, Some(key.placement))?;
                self.select_event(note);
                let message = if let Some(source) = source {
                    self.inspect_stage(
                        project,
                        self.layout.focus(),
                        source.node,
                        Some(source.step),
                        false,
                        live,
                    )?;
                    self.clear_material_query();
                    let name = project
                        .node(source.node)
                        .context("Source missing")?
                        .display_name();
                    format!(
                        "{name} · source offset {} / step {}",
                        source.step,
                        source.step + 1
                    )
                } else {
                    self.begin_material(EditScope::Placement(key.placement));
                    self.move_material_cursor(project, note.local_step as usize, 0);
                    "Placement-local occurrence · underlying node stays unchanged".into()
                };
                (LeaveFollow, Some(message))
            }
            Visit::LocalScope(placement) => {
                let held = self
                    .pattern_canvas_focused()
                    .then(|| self.material_state().occurrence)
                    .flatten();
                let id = placement
                    .or_else(|| held.map(|at| at.placement))
                    .or(self.selection().placement())
                    .context("Select a placement")?;
                if held.is_some_and(|at| at.placement == id) {
                    self.material_context(project).check()?;
                    self.change_material_scope(
                        project,
                        self.layout.focus(),
                        MaterialEditScope::PlacementLocal(id),
                    )?;
                } else {
                    self.visit_placement(project, super::PlacementVisit::Local(id))?;
                }
                (
                    LeaveFollow,
                    Some("Placement-relative exceptions · shared sources remain linked".into()),
                )
            }
        };
        self.push_navigation(origin);
        self.activate_focused_lens(project);
        self.follow_selection(project);
        self.suppress_cross_deck_hover();
        Ok(Some(Visited { cursor, message }))
    }

    fn visit_placement(
        &mut self,
        project: &Project,
        visit: super::PlacementVisit,
    ) -> Result<Option<Home>> {
        use super::PlacementVisit;
        let (block, step) = match visit {
            PlacementVisit::Named(id) | PlacementVisit::Local(id) => {
                let block = self
                    .arrange()
                    .block(project, id)
                    .context("Placement missing")?;
                let step = block.start_step().max(0) as u32;
                (
                    block,
                    step.min(project.arrangement_steps().saturating_sub(1) as u32),
                )
            }
            PlacementVisit::Hit {
                lane,
                placement,
                step,
            } => {
                if !self.score_hit(project, lane, placement, step) {
                    return Ok(None);
                }
                let block = super::score::block_at(project, Some(lane), step, placement)
                    .context("Placement missing")?;
                (block, step)
            }
        };
        let lane = block.lane;
        let id = block.id();
        let rack = project.lane(lane).context("Lane missing")?.rack;
        let local = matches!(visit, PlacementVisit::Local(_));
        let material = match block.as_play() {
            Some(place) => TileWorkspace::material_at(
                project,
                lane,
                step,
                place,
                block.home.instance().map(|v| v.id),
            ),
            None => TileWorkspace::score_material_at(project, lane, step),
        };
        if let Some((at, output, cursor)) = material {
            self.inspect_placement(at, output, cursor, Some(id))?;
            self.layout.set_zoom(false);
        } else {
            ensure!(!local, "Placement has no material to edit");
            self.show_lens(Deck::song(DeckKind::Arrange))?;
        }
        if matches!(visit, PlacementVisit::Hit { .. }) {
            self.anchor_score_selection(project, Some(lane), step);
        }
        self.focus_resolved_block(&block, rack, step);
        self.set_score_inline(crate::layout::ScoreInlineFocus::Placement(id));
        if local {
            self.begin_material(EditScope::Placement(id));
        }
        Ok(Some(block.home))
    }

    pub(in crate::controller::editor) fn focus_visible_tile(
        &mut self,
        project: &Project,
        tile: TileId,
    ) -> Option<()> {
        if !self.layout.visible().contains(&tile) {
            return None;
        }
        if self.layout.focus() != tile {
            self.layout.set_focus(tile);
            self.activate_focused_lens(project);
        }
        Some(())
    }

    pub(in crate::controller::editor) fn activate_focused_lens(
        &mut self,
        project: &Project,
    ) -> Option<EditScope> {
        let deck = self.layout.focused()?;
        match (deck.kind, deck.target) {
            (DeckKind::Arrange, _) => self.activate_score(project),
            (DeckKind::Bank, _) => self.activate_bank(project),
            (DeckKind::Mixer, Target::Rack(rack)) => self.select_rack(rack),
            (DeckKind::Pattern, Target::Node(id)) => {
                let scope = deck.state.material.step_scope();
                self.select_node(Some(id));
                self.reconcile_focus(project);
                return Some(scope);
            }
            _ => {}
        }
        None
    }

    /// Drop decks whose objects were deleted.
    pub(super) fn retain_decks(&mut self, project: &Project) {
        let exists = |deck: &Deck| match deck.target {
            Target::Song => true,
            Target::Node(id) => project.node(id).is_some(),
            Target::Orbit(inst) => inst
                .is_none_or(|id| project.instance(id).is_some() || project.section(id).is_some()),
            Target::Sample { rack, zone, module } => project
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .and_then(|z| z.module(module))
                .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_))),
            Target::Rack(r) => project.rack_ref(r).is_some(),
            Target::Effect(id) => project.device(id).is_some(),
        };
        self.layout.retain(exists);
    }

    pub(crate) fn follow_selection(&mut self, project: &Project) {
        let selection = self.selection();
        let visit = self.score_state().orbit_visit(project);
        let sampler = selection
            .voice_rack(project)
            .and_then(|rack| self.sampler_target_for_rack(project, rack));
        self.layout.retarget_unpinned(|tile| {
            tile.deck
                .kind
                .follow_target(selection, || visit, || sampler)
        });
    }

    fn new_lens(&self, kind: DeckKind, target: Target) -> Deck {
        let mut deck = Deck::new(kind, target);
        if kind == DeckKind::Arrange {
            deck.state.score.position = self.arrange().fork();
        } else if kind == DeckKind::Bank {
            deck.state.bank = self.bank().clone();
        } else if kind == DeckKind::Macros {
            deck.state.macros = *self.macros();
        }
        deck
    }

    /// A detached cursor is relevant only after the last tile of its kind leaves.
    fn remember_removed(&mut self, deck: &Deck) {
        if self.layout.find_kind(deck.kind).is_some() {
            return;
        }
        match deck.kind {
            DeckKind::Arrange => self.fallback_score_state = deck.state.score.clone(),
            DeckKind::Bank => self.fallback_bank = deck.state.bank.clone(),
            DeckKind::Macros => self.fallback_macros = deck.state.macros,
            DeckKind::Mixer => self.fallback_mixer = deck.state.mixer,
            DeckKind::Rack
            | DeckKind::Effect
            | DeckKind::Orbit
            | DeckKind::Output
            | DeckKind::Take
            | DeckKind::Midi
            | DeckKind::Graph
            | DeckKind::Pattern
            | DeckKind::Sample => {}
        }
    }

    fn close_lens(&mut self, id: TileId) -> Result<Deck> {
        let deck = self
            .layout
            .close_tile(id)
            .context("Cannot close the last remaining tile")?;
        self.remember_removed(&deck);
        Ok(deck)
    }

    fn show_lens(&mut self, mut deck: Deck) -> Result<()> {
        let existing = match deck.kind {
            DeckKind::Arrange => self.active_score_tile(),
            DeckKind::Bank | DeckKind::Macros => self.lens_id(deck.kind, None),
            _ => None,
        };
        if let Some(tile) = existing {
            self.layout.set_zoom(false);
            self.layout.set_focus(tile);
            return Ok(());
        }
        match deck.kind {
            DeckKind::Arrange => deck.state.score = self.fallback_score_state.clone(),
            DeckKind::Bank | DeckKind::Macros => deck = self.new_lens(deck.kind, deck.target),
            DeckKind::Mixer if self.layout.find_kind(deck.kind).is_none() => {
                deck.state.mixer = self.fallback_mixer;
            }
            _ => {}
        }
        if let Some(previous) = self.layout.show(deck)? {
            self.remember_removed(&previous);
        }
        Ok(())
    }

    fn change_lens(&mut self, id: TileId, kind: DeckKind, target: Target) -> bool {
        let Some(current) = self.layout.deck(id) else {
            return false;
        };
        if current.kind == kind {
            return self.layout.set_focus(id);
        }
        let deck = self.new_lens(kind, target);
        let Some(previous) = self.layout.replace_deck(id, deck) else {
            return false;
        };
        self.remember_removed(&previous);
        true
    }

    fn keep_only_focused(&mut self) {
        self.remember_current_lenses();
        self.layout.only();
    }

    /// Report the focused canvas first, then prefer a following canvas over a pin.
    fn active_canvas(&self) -> Workspace {
        if let Some(canvas) = self.layout.focused().and_then(|deck| deck.kind.canvas()) {
            return canvas;
        }
        let tiles = self.layout.tiles();
        tiles
            .iter()
            .filter(|tile| !tile.pinned)
            .chain(tiles.iter().filter(|tile| tile.pinned))
            .find_map(|tile| tile.deck.kind.canvas())
            .unwrap_or(Workspace::Arrange)
    }

    pub(crate) fn split_deck(
        &mut self,
        tile: TileId,
        axis: SplitAxis,
        deck: Deck,
    ) -> Result<TileId> {
        ensure!(self.layout.tile(tile).is_some(), "Tile not found");
        self.layout
            .split_tile(tile, axis, deck)
            .context("Maximum tile count reached")
    }

    fn inspect_placement(
        &mut self,
        at: MaterialOccurrence,
        output: Id,
        cursor: usize,
        selected: Option<Id>,
    ) -> Result<()> {
        let is_silence = selected != Some(at.placement);
        let target = layout::Target::Node(output);
        let available = self
            .layout
            .tiles()
            .into_iter()
            .find(|t| t.deck.kind == DeckKind::Pattern && !t.pinned)
            .map(|t| t.id);
        let tile = if let Some(tile) = available {
            tile
        } else {
            let deck = layout::Deck::new(DeckKind::Pattern, target);
            let layout = &mut self.layout;
            if let Some(existing) = layout.find_kind(DeckKind::Pattern) {
                layout
                    .split_tile(existing, layout::SplitAxis::Horizontal, deck)
                    .context("No space for a following Material Rack")?
            } else {
                self.show_lens(deck)?;
                self.layout.focus()
            }
        };
        self.layout.set_focus(tile);
        let deck = self.layout.deck_mut(tile).context("Material Rack closed")?;
        deck.bind_placement(at, output, cursor);
        if is_silence {
            deck.state.material.trace_open = true;
        }
        Ok(())
    }

    pub(crate) fn follow_placement(&mut self, anchor: Option<(MaterialOccurrence, Id, usize)>) {
        if let Some((_, output, _)) = anchor {
            self.select_node(Some(output));
        }
        let selected = self.arrange().placement;
        self.layout.following_materials_mut(|deck| match anchor {
            Some((at, output, cursor)) => {
                deck.bind_placement(at, output, cursor);
                deck.state.material.trace_open |= selected != Some(at.placement);
            }
            None if deck.state.material.occurrence.is_some() => {
                deck.state.material.reset_for_retarget()
            }
            None => {}
        });
    }

    pub(crate) fn reveal_form(&mut self) {
        if let Some(tile) = self
            .active_score_tile()
            .and_then(|id| self.layout.tile_mut(id))
        {
            tile.show_form = true;
        }
    }

    pub(crate) fn promote_created_rack(&mut self, rack: RackRef) {
        self.layout.promote_bank_placeholder_to_rack(rack);
    }

    pub(in crate::controller::editor) fn rebind_project(
        &mut self,
        previous: &Project,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) {
        let document = playback.document();
        let current = document.project();
        let mut rows = Vec::new();
        for tile in self.layout.tiles() {
            let (DeckKind::Rack, Target::Rack(rack)) = (tile.deck.kind, tile.deck.target) else {
                continue;
            };
            let (Some(old), Some(new)) = (previous.rack_ref(rack), current.rack_ref(rack)) else {
                continue;
            };
            if old
                .chain
                .iter()
                .map(|d| d.id)
                .eq(new.chain.iter().map(|d| d.id))
                && old.out().sends() == new.out().sends()
            {
                continue;
            }
            let controls = |project| {
                let params = Parameters::new(
                    project,
                    playback.performance(),
                    assets,
                    f64::from(self.arrange().step),
                );
                Controls::new(self, params, document.flags())
                    .for_rack_ui(Detail::Rack(rack), Some(&tile.deck.state.rack))
            };
            let before = controls(previous);
            let Some(selected) = before.get(tile.deck.state.control_cursor) else {
                continue;
            };
            if !matches!(selected.target, ControlTarget::Text) {
                if let Some(index) = controls(current)
                    .iter()
                    .position(|row| row.target == selected.target)
                {
                    rows.push((tile.id, index));
                }
            }
        }
        self.layout.rebind_project(previous, current);
        for (tile, index) in rows {
            if let Some(deck) = self.layout.deck_mut(tile) {
                deck.state.control_cursor = index;
            }
        }
        self.fallback_mixer
            .rebind(self.selection().rack(), previous, current);
        self.fallback_rack_ui
            .rebind(previous, current, &mut self.fallback_control_cursor);
    }

    pub(crate) fn focus_material_replacement(&mut self, id: Id) {
        self.select_node(Some(id));
        if let Some(deck) = self
            .layout
            .focused_mut()
            .filter(|d| d.kind == DeckKind::Pattern)
        {
            deck.target = Target::Node(id);
        }
    }
}

impl TileWorkspace {
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The currently focused deck's kind (single source of truth for key dispatch).
    pub fn focused_deck_kind(&self) -> Option<DeckKind> {
        self.layout.focused().map(|d| d.kind)
    }

    pub fn focused_canvas(&self) -> Option<Workspace> {
        self.focused_deck_kind().and_then(DeckKind::canvas)
    }

    pub fn workspace(&self) -> Workspace {
        self.active_canvas()
    }

    /// Coarse focus region derived purely from the focused deck.
    pub fn focus(&self) -> Focus {
        match self.focused_deck_kind() {
            Some(DeckKind::Bank) => Focus::Library,
            Some(kind) if kind.is_object() => Focus::Inspector,
            _ => Focus::Canvas,
        }
    }

    pub fn arrange_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Arrange)
    }

    pub fn pattern_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Pattern)
    }

    pub fn sample_deck_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Sample)
    }

    pub fn mixer_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Mixer)
    }

    pub fn bank_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Bank)
    }
}

/// Admission and focus changes belong to the layout owner. The editor
/// restores its own overlay and keyboard context when returning to a visit.
pub(in crate::controller) enum TileUpdate {
    Unchanged,
    Message(String),
    Focus(Option<String>),
    Restore(Box<Navigation>),
    Visit(Visit),
}

impl TileWorkspace {
    pub(in crate::controller::editor) fn reframe(
        &mut self,
        document: &Document,
        assets: &AssetCatalogs,
        operation: WorkspaceOp,
        inspecting: bool,
    ) -> Result<TileUpdate> {
        use WorkspaceOp::*;
        let project = document.project();
        let focused = self.layout.focus();
        let result = match operation {
            SetMonitor(visible) => self.monitor(visible)?,
            OpenDeck(kind) => self.open_lens(document, assets, kind, inspecting)?,
            OpenSoundRack { tile, lane, rack } => {
                if !self.is_sound_destination(project, tile, lane, rack) {
                    return Ok(TileUpdate::Unchanged);
                }
                TileUpdate::Visit(Visit::Rack(RackRef::Rack(rack)))
            }
            SetDeckVisible(visible) => self.set_object_visible(project, visible)?,
            FocusTile(tile) => {
                if tile == focused || !self.layout.set_focus(tile) {
                    return Ok(TileUpdate::Unchanged);
                }
                TileUpdate::Focus(None)
            }
            NextTile(forward) => {
                self.layout.cycle(forward);
                TileUpdate::Focus(None)
            }
            MoveFocus(direction) => {
                if self.layout.move_focus(direction) {
                    TileUpdate::Focus(None)
                } else {
                    TileUpdate::Message("No deck that way".into())
                }
            }
            ApplyWorkspacePreset(preset) => {
                let layout = self.preset_layout(preset, !project.racks.is_empty());
                self.install_preset(layout);
                if preset == WorkspacePreset::SongMap {
                    self.seed_graph(project, self.layout.focus());
                }
                TileUpdate::Focus(Some(format!("Workspace → {}", preset.label())))
            }
            ResizeSplit { split, ratio } => {
                ensure!(ratio.is_finite(), "Split ratio must be finite");
                self.layout.resize_split(split, ratio);
                TileUpdate::Unchanged
            }
            DockTile { src, dst, zone } => {
                if !self.layout.dock_tile(src, dst, zone) {
                    return Ok(TileUpdate::Unchanged);
                }
                TileUpdate::Focus(Some(format!("Tiled · {}", zone.label())))
            }
            SplitTile { tile, axis, kind } => {
                let source = self.layout.deck(tile).context("Tile not found")?;
                let kind = kind.unwrap_or(match source.kind {
                    DeckKind::Rack => DeckKind::Mixer,
                    DeckKind::Mixer => DeckKind::Graph,
                    _ => DeckKind::Pattern,
                });
                let deck = self.new_lens(kind, self.live_target_for_kind(project, kind));
                let label = deck.label(project);
                self.split_deck(tile, axis, deck)?;
                TileUpdate::Focus(Some(format!("Split tile · added {label}")))
            }
            CloseTile(tile) => self.close_tile(project, tile)?,
            OnlyFocused => {
                self.keep_only_focused();
                TileUpdate::Focus(Some("Closed the other tiles".into()))
            }
            ToggleTilePin(tile) => self.pin(project, tile, None)?,
            SetPinned(pin) => self.pin(project, focused, Some(pin))?,
            SetTileKind { tile, kind } => self.replace_kind(project, tile, kind),
            CycleTileKind(tile) => {
                let kind = self
                    .layout
                    .deck(tile)
                    .context("Tile missing")?
                    .kind
                    .next_switch_kind();
                self.replace_kind(project, tile, kind)
            }
            ToggleForm => {
                if self.layout.find_kind(DeckKind::Arrange).is_none() {
                    self.open_score(inspecting)?;
                }
                let tile = self
                    .layout
                    .active_tile_id_for_kind(DeckKind::Arrange)
                    .context("Score unavailable")?;
                return self.reframe(
                    document,
                    assets,
                    WorkspaceOp::ToggleTileForm(tile),
                    inspecting,
                );
            }
            ToggleTileForm(tile) => match self.layout.toggle_tile_form(tile) {
                None => TileUpdate::Unchanged,
                Some(on) => TileUpdate::Message(
                    if on {
                        "Section Form rail shown"
                    } else {
                        "Section Form rail hidden"
                    }
                    .into(),
                ),
            },
            ToggleTileZoom(tile) => {
                if !self.layout.set_focus(tile) {
                    return Ok(TileUpdate::Unchanged);
                }
                self.layout.toggle_zoom();
                if tile == focused {
                    TileUpdate::Unchanged
                } else {
                    TileUpdate::Focus(None)
                }
            }
            ActivateTrailCrumb(index) => {
                let Some(destination) = self.trail_entries().get(index).and_then(|(_, i)| *i)
                else {
                    return Ok(TileUpdate::Unchanged);
                };
                self.return_to(destination)
                    .map_or(TileUpdate::Unchanged, |n| TileUpdate::Restore(Box::new(n)))
            }
            Back if self.dismiss_patchbay_cable() => {
                TileUpdate::Message("Patchbay · cable deselected".into())
            }
            Back if self.layout.zoomed() => {
                self.layout.set_zoom(false);
                TileUpdate::Unchanged
            }
            Back => self.pop_navigation().map_or_else(
                || TileUpdate::Message("At the start of the trail".into()),
                |n| TileUpdate::Restore(Box::new(n)),
            ),
        };
        if matches!(result, TileUpdate::Focus(_)) {
            self.activate_focused_lens(project);
            self.follow_selection(project);
            if !matches!(operation, FocusTile(_) | ToggleTileZoom(_)) {
                self.suppress_cross_deck_hover();
            }
        }
        Ok(result)
    }

    fn monitor(&mut self, visible: bool) -> Result<TileUpdate> {
        let before = self.layout.focus();
        self.layout.set_output_visible(visible)?;
        let label = format!(
            "Output monitor {}",
            if visible { "shown" } else { "hidden" }
        );
        Ok(if self.layout.focus() == before {
            TileUpdate::Message(label)
        } else {
            TileUpdate::Focus(Some(label))
        })
    }

    fn set_object_visible(&mut self, project: &Project, visible: bool) -> Result<TileUpdate> {
        if visible {
            let tiles = self.layout.tiles();
            let shown = tiles
                .iter()
                .find(|t| t.pinned && t.deck.kind.is_object())
                .or_else(|| tiles.iter().find(|t| t.deck.kind.is_object()))
                .map(|t| t.id);
            if let Some(tile) = shown {
                self.layout.set_zoom(false);
                self.layout.set_focus(tile);
                return Ok(TileUpdate::Focus(None));
            }
            let selection = self.selection();
            let rack = if self.workspace() == Workspace::Mixer {
                selection.rack()
            } else {
                selection
                    .voice_rack(project)
                    .map_or(selection.rack(), RackRef::Rack)
            };
            Ok(TileUpdate::Visit(Visit::Rack(rack)))
        } else if self.focus() == Focus::Inspector {
            self.close_tile(project, self.layout.focus())
        } else {
            Ok(TileUpdate::Unchanged)
        }
    }

    fn close_tile(&mut self, project: &Project, tile: TileId) -> Result<TileUpdate> {
        let closed = self.close_lens(tile)?;
        Ok(TileUpdate::Focus(Some(format!(
            "Closed {}",
            closed.label(project)
        ))))
    }

    fn pin(
        &mut self,
        project: &Project,
        tile: TileId,
        requested: Option<bool>,
    ) -> Result<TileUpdate> {
        let current = self.layout.tile(tile).context("Nothing to pin")?;
        if requested == Some(current.pinned) {
            return Ok(TileUpdate::Unchanged);
        }
        let target = (!current.pinned).then(|| self.displayed_target(project, &current.deck));
        if !current.pinned && current.deck.kind == DeckKind::Graph && self.layout.focus() != tile {
            self.seed_graph(project, tile);
        }
        let pinned = self
            .layout
            .toggle_pin(tile, target)
            .context("Nothing to pin")?;
        self.follow_selection(project);
        let label = self
            .layout
            .deck(tile)
            .context("Pinned tile missing")?
            .label(project);
        Ok(TileUpdate::Message(if pinned {
            format!("Pinned {label} · locked to this target")
        } else {
            format!("Unpinned {label} · follows selection")
        }))
    }

    fn replace_kind(&mut self, project: &Project, id: TileId, kind: DeckKind) -> TileUpdate {
        let target = self.live_target_for_kind(project, kind);
        if self.change_lens(id, kind, target) {
            TileUpdate::Focus(Some(format!("Lens → {}", kind.lens_name())))
        } else {
            TileUpdate::Unchanged
        }
    }

    fn open_lens(
        &mut self,
        document: &Document,
        assets: &AssetCatalogs,
        kind: DeckKind,
        inspecting: bool,
    ) -> Result<TileUpdate> {
        let project = document.project();
        let target = match kind {
            DeckKind::Rack => {
                return Ok(TileUpdate::Visit(Visit::Rack(
                    self.rack_for_navigation(project)?,
                )))
            }
            DeckKind::Mixer => Target::Rack(self.rack_for_navigation(project)?),
            DeckKind::Effect => {
                let Target::Effect(id) = self.live_target_for_kind(project, kind) else {
                    bail!("No effect to open")
                };
                return Ok(TileUpdate::Visit(Visit::Effect(id)));
            }
            DeckKind::Pattern => {
                if let Some((at, output, cursor)) = self.material_from_score(project) {
                    let origin = self
                        .layout
                        .find_kind(kind)
                        .is_none()
                        .then(|| self.navigation(inspecting));
                    self.inspect_placement(at, output, cursor, self.selection().placement())?;
                    self.layout.set_zoom(false);
                    if let Some(origin) = origin {
                        self.push_navigation(origin);
                    }
                    return Ok(TileUpdate::Focus(None));
                }
                self.selection()
                    .node()
                    .or_else(|| project.nodes.first().map(|n| n.id))
                    .map_or(Target::Song, Target::Node)
            }
            DeckKind::Sample => {
                if let Some((rack, zone, module)) = self.resolve_sample_deck_target(project) {
                    let key = module_sample_key(rack, zone, module);
                    let frames = assets
                        .resolved()
                        .sample(key)
                        .map_or(0, |sample| sample.frames);
                    return Ok(TileUpdate::Visit(Visit::Sample { key, frames }));
                }
                Target::Song
            }
            DeckKind::Orbit => Target::Orbit(self.active_orbit_instance_id(project)),
            DeckKind::Output => return self.monitor(true),
            DeckKind::Arrange
            | DeckKind::Take
            | DeckKind::Graph
            | DeckKind::Macros
            | DeckKind::Midi
            | DeckKind::Bank => Target::Song,
        };
        let origin = self
            .layout
            .find(kind, target)
            .is_none()
            .then(|| self.navigation(inspecting));
        self.show_lens(Deck::new(kind, target))?;
        if let Some(origin) = origin {
            self.push_navigation(origin);
        }
        Ok(TileUpdate::Focus(None))
    }

    pub(crate) fn displayed_target(&self, project: &Project, deck: &Deck) -> Target {
        match (deck.kind, deck.target) {
            (DeckKind::Orbit, Target::Orbit(None)) => self.live_target_for_kind(project, deck.kind),
            (DeckKind::Sample, Target::Song) => Target::Song,
            (_, Target::Song) => self.live_target_for_kind(project, deck.kind),
            (_, target) => target,
        }
    }

    fn live_target_for_kind(&self, project: &Project, kind: DeckKind) -> Target {
        if kind == DeckKind::Effect {
            return match self.detail() {
                Detail::Effect(id) => Target::Effect(id),
                _ => project
                    .rack_ref(self.selection().rack())
                    .and_then(|rack| rack.chain.first())
                    .or_else(|| project.all_effects().next())
                    .map_or(Target::Song, |d| Target::Effect(d.id)),
            };
        }
        kind.follow_target(
            self.selection(),
            || self.active_orbit_instance_id(project),
            || self.resolve_sample_deck_target(project),
        )
        .unwrap_or(Target::Song)
    }

    /// Validate the whole requested layout before replacing any current lens.
    pub(in crate::controller) fn prepare_config_layout(
        &self,
        project: &Project,
        preset: u8,
        show_output: bool,
    ) -> Result<ConfiguredLayout> {
        let preset = WorkspacePreset::from_index(preset)
            .filter(|preset| *preset != WorkspacePreset::Compose);
        let mut layout = preset.map_or_else(
            || self.layout.clone(),
            |preset| self.preset_layout(preset, !project.racks.is_empty()),
        );
        layout.set_output_visible(show_output)?;
        Ok(ConfiguredLayout { layout, preset })
    }

    pub(in crate::controller::editor) fn apply_config_layout(
        &mut self,
        project: &Project,
        change: ConfiguredLayout,
    ) {
        if let Some(preset) = change.preset {
            self.install_preset(change.layout);
            if preset == WorkspacePreset::SongMap {
                self.seed_graph(project, self.layout.focus());
            }
        } else {
            self.layout = change.layout;
        }
        self.activate_focused_lens(project);
        self.follow_selection(project);
        self.suppress_cross_deck_hover();
    }

    /// Rendering and pointer activation use the same ordered deck identities.
    /// The current destination has no back index.
    pub fn trail_entries(&self) -> Vec<(&Deck, Option<usize>)> {
        let raw = self
            .back_entries()
            .iter()
            .enumerate()
            .filter_map(|(index, visit)| visit.focused().map(|deck| (deck, Some(index))))
            .chain(self.layout.focused().map(|deck| (deck, None)));
        let mut crumbs: Vec<(&Deck, Option<usize>)> = Vec::new();
        for (deck, index) in raw {
            if let Some(position) = crumbs
                .iter()
                .position(|(prior, _)| prior.same_subject(deck))
            {
                crumbs.truncate(position);
            }
            crumbs.push((deck, index));
        }
        let first = crumbs.len().saturating_sub(MAX_TRAIL_CRUMBS);
        crumbs.drain(..first);
        crumbs
    }

    /// Whether an object inspector deck (`Instrument`, `Effect`, `Lane`, `Placement`, `Channel`) is visible.
    pub fn deck_visible(&self) -> bool {
        self.layout.active_object_tile_id().is_some()
    }

    /// Whether the active context object deck is pinned in the split layout.
    pub fn deck_pinned(&self) -> bool {
        self.layout
            .active_object_tile_id()
            .is_some_and(|tile_id| self.layout.is_pinned(tile_id))
    }

    /// Whether an object inspector deck is zoomed full-screen (`zz`).
    pub fn deck_zoomed(&self) -> bool {
        self.layout.zoomed() && self.layout.focused().is_some_and(|d| d.kind.is_object())
    }

    /// Whether a non-object workspace deck (`Arrange`, `Pattern`, `Mixer`, `Bank`, `Sample`, etc.) is zoomed full-screen.
    pub fn workspace_zoomed(&self) -> bool {
        self.layout.zoomed() && !self.layout.focused().is_some_and(|d| d.kind.is_object())
    }

    /// Whether the Output Monitor bar is currently present in [`Layout`].
    pub fn monitor_visible(&self) -> bool {
        self.layout.find_kind(DeckKind::Output).is_some()
    }

    /// Whether a deck kind is shown, for views that adapt to their neighbours.
    pub fn deck_visible_kind(&self, kind: DeckKind) -> bool {
        self.layout.find_kind(kind).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{NodeBody, Project};
    use cadence_core::music::{NoteEvent, Pitch};

    fn test_app() -> App {
        App::new_in_memory(Project::demo(), PathBuf::from("decks_test.json")).unwrap()
    }

    #[test]
    fn full_pinned_layout_rejects_inspection_without_rebinding_the_score() {
        let mut app = test_app();
        app.view(crate::WorkspaceOp::OnlyFocused).unwrap();
        let score = app.layout().focus();
        if !app.layout().is_pinned(score) {
            app.view(crate::WorkspaceOp::ToggleTilePin(score)).unwrap();
        }
        for _ in 1..layout::MAX_TILES {
            app.view(crate::WorkspaceOp::SplitTile {
                tile: score,
                axis: SplitAxis::Vertical,
                kind: Some(DeckKind::Graph),
            })
            .unwrap();
            app.view(crate::WorkspaceOp::ToggleTilePin(app.layout().focus()))
                .unwrap();
        }
        app.view(WorkspaceOp::FocusTile(score)).unwrap();
        let lane = app.document().project().lanes[0].id;
        app.view(crate::Cursor::Score(Some(lane), 0)).unwrap();
        assert!(app.editor().workspace().selection().placement().is_some());
        if !app.layout().zoomed() {
            app.studio(crate::StudioCommand::ToggleZoom).unwrap();
        }
        let before = app.layout().clone();
        let trail = app.frame_view(&Default::default(), "").chrome.trail;
        assert!(app
            .studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .is_err());
        assert_eq!(app.layout(), &before);
        assert_eq!(app.frame_view(&Default::default(), "").chrome.trail, trail);
    }

    #[test]
    fn trail_collapses_revisit_cycles_while_preserving_esc_back_navigation() {
        let mut app = test_app();
        let node_id = app.document().project().nodes[0].id;
        let node_name = app.document().project().nodes[0].display_name();
        app.view(crate::ViewOp::SelectNode { node: node_id })
            .unwrap();

        for _ in 0..8 {
            app.studio(crate::StudioCommand::GoDeck(DeckKind::Mixer))
                .unwrap();
            app.studio(crate::StudioCommand::GoDeck(DeckKind::Graph))
                .unwrap();
            app.studio(crate::StudioCommand::OpenNode(node_id)).unwrap();
        }

        let trail = app.frame_view(&Default::default(), "").chrome.trail;
        assert_eq!(
            trail,
            vec!["SCORE".to_string(), format!("MATERIAL RACK {node_name}")],
            "revisit cycles must collapse back to the revisited crumb"
        );

        // Esc still unwinds back through the immediately preceding navigation steps.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Graph)
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Mixer)
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Pattern)
        );
    }

    #[test]
    fn trail_bounds_long_distinct_chains_keeping_recent_crumbs() {
        let mut app = test_app();
        let mut created = Vec::new();
        for i in 1..=9 {
            let name = format!("Phrase {i}");
            app.author(crate::MaterialEdit::CreateNode {
                name: Some(name.clone()),
                body: NodeBody::Notes {
                    length_steps: 1,
                    events: vec![NoteEvent::note(0, Pitch::degree(1))],
                },
            })
            .unwrap();
            let id = app
                .document()
                .project()
                .nodes
                .iter()
                .find(|n| n.name_str() == Some(name.as_str()))
                .unwrap()
                .id;
            created.push((id, name));
        }

        for &(id, _) in &created {
            app.view(crate::ViewOp::SelectNode { node: id }).unwrap();
        }

        let trail = app.frame_view(&Default::default(), "").chrome.trail;
        assert_eq!(trail.len(), MAX_TRAIL_CRUMBS);
        let expected: Vec<String> = created[created.len() - MAX_TRAIL_CRUMBS..]
            .iter()
            .map(|(_, name)| format!("MATERIAL RACK {name}"))
            .collect();
        assert_eq!(trail, expected);

        // Esc still returns to the immediately previous distinct node.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.editor().workspace().selection().node(),
            Some(created[created.len() - 2].0)
        );
    }

    #[test]
    fn sibling_pinned_racks_keep_independent_tabs_and_slots() {
        let mut app = test_app();
        let rack0 = app.document().project().voice_racks().next().unwrap().id;
        let rack1 = app.document().project().voice_racks().nth(1).unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack0)))
            .unwrap();
        let tile0 = app.layout().focus();
        app.view(crate::WorkspaceOp::ToggleTilePin(tile0)).unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SetRackStripScroll(3)),
        )
        .unwrap();

        app.view(crate::WorkspaceOp::SplitTile {
            tile: tile0,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Rack),
        })
        .unwrap();
        let tile1 = app.layout().focus();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack1)))
            .unwrap();
        app.view(crate::WorkspaceOp::ToggleTilePin(tile1)).unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        app.view(crate::Cursor::Panel(1)).unwrap();
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SetRackStripScroll(0)),
        )
        .unwrap();

        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        let slot0 = fv.decks.iter().find(|d| d.id == tile0).unwrap();
        let slot1 = fv.decks.iter().find(|d| d.id == tile1).unwrap();
        let crate::view::DeckView::Rack(v0) = &slot0.view else {
            panic!("expected Rack view on tile0");
        };
        let crate::view::DeckView::Rack(v1) = &slot1.view else {
            panic!("expected Rack view on tile1");
        };
        assert_eq!(v0.rack_ref, RackRef::Rack(rack0));
        assert_eq!(v1.rack_ref, RackRef::Rack(rack1));
        let crate::view::RackLensVisualView::Voice(r0) = &v0.visual else {
            panic!("expected Voice Rack visual on tile0");
        };
        let crate::view::RackLensVisualView::Voice(r1) = &v1.visual else {
            panic!("expected Voice Rack visual on tile1");
        };
        assert_eq!(r0.active_tab, RackTab::Patchbay);
        assert_eq!(r1.active_tab, RackTab::Panel);
        assert_eq!(r0.strip_scroll, 3);
        assert_eq!(r1.strip_scroll, 0);
    }

    #[test]
    fn sibling_pinned_patterns_keep_independent_zoom_and_scroll() {
        let mut app = test_app();
        let project = app.document().project();
        let mut notes = project
            .nodes
            .iter()
            .filter(|n| matches!(project.node_type(n.id), Ok(NodeType::Notes)));
        let node0 = notes.next().unwrap().id;
        let node1 = notes.next().unwrap().id;
        app.view(crate::ViewOp::SelectNode { node: node0 }).unwrap();
        app.studio(crate::StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        let tile0 = app.layout().focus();
        app.view(crate::WorkspaceOp::ToggleTilePin(tile0)).unwrap();
        let target = crate::pointer::ViewportTarget::tile(tile0, DeckKind::Pattern);
        app.view(crate::pointer::ViewportOp::ResetDeckZoom { target })
            .unwrap();
        app.view(crate::pointer::ViewportOp::ZoomDeckHorizontal {
            target,
            factor: 2.0,
            anchor: None,
        })
        .unwrap();
        app.view(crate::pointer::ViewportOp::ZoomDeckVertical {
            target,
            factor: 1.75,
        })
        .unwrap();
        app.view(crate::pointer::ViewportOp::ScrollDeck {
            target,
            delta_x: 0.,
            delta_y: 4.,
        })
        .unwrap();

        app.view(crate::WorkspaceOp::SplitTile {
            tile: tile0,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Pattern),
        })
        .unwrap();
        let tile1 = app.layout().focus();
        app.view(crate::ViewOp::SelectNode { node: node1 }).unwrap();
        app.view(crate::WorkspaceOp::ToggleTilePin(tile1)).unwrap();
        let target = crate::pointer::ViewportTarget::tile(tile1, DeckKind::Pattern);
        app.view(crate::pointer::ViewportOp::ResetDeckZoom { target })
            .unwrap();
        app.view(crate::pointer::ViewportOp::ZoomDeckHorizontal {
            target,
            factor: 1.0,
            anchor: None,
        })
        .unwrap();
        app.view(crate::pointer::ViewportOp::ZoomDeckVertical {
            target,
            factor: 0.85,
        })
        .unwrap();
        app.view(crate::pointer::ViewportOp::ScrollDeck {
            target,
            delta_x: 0.,
            delta_y: -3.,
        })
        .unwrap();

        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        let slot0 = fv.decks.iter().find(|d| d.id == tile0).unwrap();
        let slot1 = fv.decks.iter().find(|d| d.id == tile1).unwrap();
        assert!((slot0.pattern_v_zoom - 1.75).abs() < 1e-4);
        assert_eq!(slot0.pattern_pitch_scroll, 4);
        assert!((slot1.pattern_v_zoom - 0.85).abs() < 1e-4);
        assert_eq!(slot1.pattern_pitch_scroll, -3);
    }

    #[test]
    fn undo_and_redo_restore_selection_of_newly_created_material() {
        let mut app = test_app();
        let orig_node = app.editor().workspace().selection().node();
        crate::pointer::choose_petal(
            &mut app,
            crate::RadialTarget::NewMaterial { tile: None },
            |cmd| {
                matches!(
                    cmd,
                    crate::RadialCommand::CreateRootMaterial {
                        kind: crate::RootMaterialKind::Notes,
                        ..
                    }
                )
            },
        );
        let created_node = app
            .editor()
            .workspace()
            .selection()
            .node()
            .expect("newly created root material selected");
        assert_ne!(Some(created_node), orig_node);

        app.author(crate::HistoryStep::Undo).unwrap();
        assert!(app.document().project().node(created_node).is_none());
        assert_eq!(app.editor().workspace().selection().node(), orig_node);

        app.author(crate::HistoryStep::Redo).unwrap();
        assert!(app.document().project().node(created_node).is_some());
        assert_eq!(
            app.editor().workspace().selection().node(),
            Some(created_node),
            "Redo must restore selection to the re-created material node"
        );
    }
}
