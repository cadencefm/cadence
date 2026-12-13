//! Selection, focus, the context deck and back navigation.
use super::*;
#[cfg(test)]
use cadence_core::domain::{NoteGate, Velocity};

/// Narrow outcome of edge/step navigation across the focused lens.
pub(in crate::controller) enum NavigateOutcome {
    Done,
    LeaveFollow,
    Cursor(Cursor),
    SelectDevice(devices::Row),
    TakeMove(usize),
}

/// Narrow outcome of opening/activating the focused subject on the current lens.
pub(in crate::controller) enum OpenCurrentOutcome {
    Done,
    Message(String),
    ReleaseNotes,
    OpenNode(Id),
    OpenPlacement(Id),
    OpenEffect(Id),
    OpenParameter(ParamRef),
    Prompt(value_editor::ValuePrompt),
    Audition(AuditionRequest),
    Select(SelectionEdit),
    ControlOpen(control::ControlOpenOutcome),
}

impl crate::workspace::Workspace {
    pub(super) fn navigate(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        motion: Motion,
    ) -> NavigateOutcome {
        use Motion::*;
        let project = doc.project();
        let choose = |at: usize| match motion {
            Edge(true) => usize::MAX,
            Edge(false) => 0,
            By(delta) => at.saturating_add_signed(delta),
        };
        match (self.focused_deck_kind(), motion) {
            (Some(DeckKind::Bank), Edge(end)) if !self.bank_target_is_material() => {
                self.focus_bank_slot(project, workspace::BankTarget::Edge { end });
            }
            (Some(DeckKind::Bank), _) => {
                let nodes: Vec<_> = self
                    .bank()
                    .query()
                    .visible_nodes(project)
                    .map(|node| node.id)
                    .collect();
                let id = match motion {
                    Edge(end) => {
                        self.bank_material_edge(nodes.len(), end);
                        if end {
                            nodes.last().copied()
                        } else {
                            nodes.first().copied()
                        }
                    }
                    By(delta) => self.step_bank_material(&nodes, delta),
                };
                self.browse_material(id);
                return NavigateOutcome::LeaveFollow;
            }
            (Some(DeckKind::Rack), Edge(end)) if self.rack_ui().tab == RackTab::Patchbay => {
                if let Detail::Rack(RackRef::Rack(id)) = self.detail() {
                    self.select_patchbay_edge(project, id, end)
                }
            }
            (Some(kind), _) if kind.is_object() => {
                return NavigateOutcome::Cursor(Cursor::Control(choose(self.control_cursor())))
            }
            (Some(DeckKind::Pattern), _) => {
                return NavigateOutcome::Cursor(Cursor::Step(choose(
                    self.pattern_state().position.step(),
                )))
            }
            (Some(DeckKind::Sample), Edge(end)) => {
                if let Some((rack, zone, module)) = self.resolve_sample_deck_target(project) {
                    let key = module_sample_key(rack, zone, module);
                    if let Some(sample) = assets.resolved().sample(key) {
                        self.seek_sample(
                            if end {
                                sample.frames.saturating_sub(1)
                            } else {
                                0
                            },
                            sample.frames,
                        )
                    }
                }
            }
            (Some(DeckKind::Arrange), Edge(end)) => {
                let step = if !end {
                    0
                } else if self.on_placements() {
                    project
                        .bar_map()
                        .bar_start(project.bars.get().saturating_sub(1)) as u32
                } else {
                    project.arrangement_steps().saturating_sub(1) as u32
                };
                return NavigateOutcome::Cursor(Cursor::Score(None, step));
            }
            (Some(DeckKind::Arrange), By(_)) => {
                let groups = self.arrange().visible_groups(project);
                let current = self
                    .selection()
                    .lane()
                    .and_then(|id| groups.iter().position(|group| group.lane_ids.contains(&id)))
                    .unwrap_or_default();
                if let Some(next) = groups.get(choose(current).min(groups.len().saturating_sub(1)))
                {
                    return NavigateOutcome::Cursor(Cursor::Lane(next.primary_lane_id));
                }
            }
            (Some(DeckKind::Mixer), _) => {
                let current = workspace::mixer::strips(project)
                    .position(|rack| rack.rack_ref() == self.selection().rack())
                    .unwrap_or_default();
                if let Some(next) =
                    workspace::mixer::strips(project).nth(choose(current).min(project.racks.len()))
                {
                    self.select_mixer_strip(project, next.rack_ref());
                }
            }
            (Some(DeckKind::Midi), Edge(end)) => {
                return NavigateOutcome::SelectDevice(if end {
                    devices::Row::Last
                } else {
                    devices::Row::First
                })
            }
            (Some(DeckKind::Graph), Edge(end)) => self.graph_edge(project, end),
            (Some(DeckKind::Take), Edge(_)) => return NavigateOutcome::TakeMove(choose(0)),
            (Some(DeckKind::Macros), Edge(_)) => {
                return NavigateOutcome::Cursor(Cursor::Macro(choose(0)))
            }
            (Some(DeckKind::Macros), By(delta)) => self.step_macro(project, delta),
            _ => {}
        }
        NavigateOutcome::Done
    }
}

#[derive(Clone, Copy)]
pub(in crate::controller) enum Motion {
    Edge(bool),
    By(isize),
}

impl crate::Editor {
    pub(in crate::controller) fn open_current(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<OpenCurrentOutcome> {
        let document = playback.document();
        let parameters = Parameters::for_edit(playback, assets, self.workspace().arrange().step);
        let project = document.project();
        let w = self.workspace();
        let controls = Controls::new(w, parameters, document.flags());
        let out = match w.focused_deck_kind() {
            Some(DeckKind::Bank) => {
                OpenCurrentOutcome::OpenNode(w.selection().node().context("Create a node first")?)
            }
            Some(DeckKind::Arrange) if w.evaluated_arrange_canvas() => {
                self.open_arrangement_inspection(document)?;
                OpenCurrentOutcome::ReleaseNotes
            }
            Some(DeckKind::Arrange) => {
                if let Some(id) = w.selection().placement() {
                    OpenCurrentOutcome::OpenPlacement(id)
                } else if let Some(lane) = w.selection().lane() {
                    let step = w.arrange().step;
                    OpenCurrentOutcome::Message(
                        self.open_place_existing_on_lane_picker(document, lane, step)?,
                    )
                } else {
                    OpenCurrentOutcome::Select(SelectionEdit::AddLane)
                }
            }
            Some(DeckKind::Pattern) => {
                let node = w
                    .selection()
                    .node()
                    .and_then(|id| project.node(id))
                    .context("Select material")?;
                let cursor = &w.pattern_state().position;
                match &node.body {
                    NodeBody::Apply { .. } if w.pattern_scope() == EditScope::Definition => {
                        let sources = node.body.sources();
                        let source = sources.get(cursor.source()).context("No selected source")?;
                        OpenCurrentOutcome::OpenNode(*source)
                    }
                    NodeBody::Values { .. } => OpenCurrentOutcome::Prompt(
                        value_editor::Fields::new(playback, w, assets)
                            .begin_value_input(String::new())?,
                    ),
                    NodeBody::Rhythm { .. } => OpenCurrentOutcome::Select(SelectionEdit::Step {
                        node: node.id,
                        step: cursor.step(),
                        change: editing::StepEdit::Toggle,
                    }),
                    _ => OpenCurrentOutcome::Audition(AuditionRequest::CurrentNote),
                }
            }
            Some(DeckKind::Mixer) => {
                if let Some(address) = controls.focused_mixer_parameter() {
                    return Ok(OpenCurrentOutcome::OpenParameter(address));
                }
                match w.mixer().slot() {
                    MixerSlot::Insert(idx) => w
                        .mixer_focused_insert(project, idx)
                        .map_or(OpenCurrentOutcome::Done, OpenCurrentOutcome::OpenEffect),
                    MixerSlot::Output => {
                        if let RackRef::Rack(rack) = w.selection().rack() {
                            OpenCurrentOutcome::Message(
                                self.open_graph_route_rack_picker(document, rack)?,
                            )
                        } else {
                            OpenCurrentOutcome::Done
                        }
                    }
                    MixerSlot::Duck(idx) => {
                        if let Some(id) = w.mixer_focused_duck(project, idx) {
                            OpenCurrentOutcome::Prompt(
                                value_editor::Fields::new(playback, w, assets)
                                    .begin_duck_value_input(id, DuckField::Depth)?,
                            )
                        } else {
                            OpenCurrentOutcome::Done
                        }
                    }
                    MixerSlot::Fader | MixerSlot::Pan | MixerSlot::Send(_) => {
                        OpenCurrentOutcome::Done
                    }
                }
            }
            Some(DeckKind::Rack | DeckKind::Effect) => {
                let Some(control) = controls.selected() else {
                    return Ok(OpenCurrentOutcome::Done);
                };
                OpenCurrentOutcome::ControlOpen(self.open_control_target(
                    playback,
                    assets,
                    control.target,
                )?)
            }
            _ => OpenCurrentOutcome::Done,
        };
        Ok(out)
    }
}

impl crate::workspace::Workspace {
    pub(crate) fn active_track_rack(&self, project: &Project) -> Option<RackRef> {
        self.track_rack(project, || self.focused_graph_entity(project))
    }

    pub(crate) fn rack_for_navigation(&self, project: &Project) -> Result<RackRef> {
        let destination = if self.pattern_canvas_focused() && self.selection().node().is_some() {
            self.material_context(project)
                .destination()?
                .map(RackRef::Rack)
        } else {
            self.active_track_rack(project)
        };
        Ok(destination.unwrap_or_else(|| self.selection().rack()))
    }
}

/// Active zone pitch bounds and default keyboard octave for a multi-zone Kit (`zones.len() > 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KitZoneLayout {
    pub raw_min_midi: u8,
    pub raw_max_midi: u8,
    pub min_midi: u8,
    pub max_midi: u8,
    pub default_octave: i8,
    pub center_midi: u8,
}

impl KitZoneLayout {
    /// True when the Kit's active zones fit within a drum-kit span (`<= 28` semitones, e.g. `C2..E4`).
    pub(crate) fn is_compact(&self) -> bool {
        self.max_midi.saturating_sub(self.min_midi) <= 28
    }

    /// Visible vertical pitch range for an empty Notes piano roll framing the Kit's active zones.
    pub(crate) fn empty_pitch_range(&self) -> (u8, u8) {
        if self.is_compact() {
            let lo = self.min_midi.saturating_sub(1);
            let hi = self
                .max_midi
                .saturating_add(1)
                .max(lo.saturating_add(13))
                .min(127);
            (lo, hi)
        } else {
            let lo = self
                .center_midi
                .saturating_sub(12)
                .min(self.min_midi.saturating_sub(1));
            let hi = lo.saturating_add(24).min(127);
            (lo, hi)
        }
    }
}

fn zone_anchor_span(zone: &cadence_core::rack::RackZone) -> (u8, u8) {
    if zone.high_midi.saturating_sub(zone.low_midi) > 24 {
        let anchor = zone.root_midi.clamp(zone.low_midi, zone.high_midi);
        (anchor, anchor)
    } else {
        (zone.low_midi, zone.high_midi)
    }
}

/// Compute active zone bounds, default keyboard octave, and vertical center MIDI note
/// for any multi-zone Voice Rack (`zones.len() > 1`). Returns `None` for single-zone Racks.
pub(crate) fn kit_zone_layout(project: &Project, rack_id: Id) -> Option<KitZoneLayout> {
    let patch = project.voice_rack(rack_id)?.voice_patch()?;
    if patch.zones.len() <= 1 {
        return None;
    }
    let mut raw_min_midi = u8::MAX;
    let mut raw_max_midi = 0u8;
    let mut min_midi = u8::MAX;
    let mut max_midi = 0u8;
    for zone in &patch.zones {
        raw_min_midi = raw_min_midi.min(zone.low_midi);
        raw_max_midi = raw_max_midi.max(zone.high_midi);
        let (lo, hi) = zone_anchor_span(zone);
        min_midi = min_midi.min(lo);
        max_midi = max_midi.max(hi);
    }
    if min_midi > max_midi {
        return None;
    }
    let default_octave = ((min_midi / 12) as i8 - 1).clamp(0, 8);
    let center_midi = if max_midi.saturating_sub(min_midi) <= 28 {
        ((u16::from(min_midi) + u16::from(max_midi)) / 2) as u8
    } else {
        min_midi.saturating_add(12).min(max_midi)
    };
    Some(KitZoneLayout {
        raw_min_midi,
        raw_max_midi,
        min_midi,
        max_midi,
        default_octave,
        center_midi,
    })
}

/// Compact per-MIDI zone labels `(midi, zone_name)` for multi-zone Voice Racks (`zones.len() > 1`),
/// sorted ascending and deduplicated by MIDI note.
pub(crate) fn kit_zone_labels(project: &Project, rack_id: Id) -> Vec<(u8, String)> {
    let Some(patch) = project.voice_rack(rack_id).and_then(Rack::voice_patch) else {
        return Vec::new();
    };
    if patch.zones.len() <= 1 {
        return Vec::new();
    }
    let mut entries: Vec<(u8, String)> = Vec::new();
    for zone in &patch.zones {
        let name = zone.name.trim();
        if name.is_empty() {
            continue;
        }
        let (lo, hi) = if zone.high_midi.saturating_sub(zone.low_midi) <= 12 {
            (zone.low_midi, zone.high_midi)
        } else {
            let anchor = zone.root_midi.clamp(zone.low_midi, zone.high_midi);
            (anchor, anchor)
        };
        for midi in lo..=hi {
            if !entries.iter().any(|(m, _)| *m == midi) {
                entries.push((midi, name.to_string()));
            }
        }
    }
    entries.sort_by_key(|(midi, _)| *midi);
    entries
}

pub(crate) fn octave_overlaps_range(octave: i8, min_midi: u8, max_midi: u8) -> bool {
    let oct_lo = crate::input::midi_note(octave, 0);
    let oct_hi = crate::input::midi_note(octave, 11);
    oct_lo <= max_midi && oct_hi >= min_midi
}

/// Only force the octave when the entire phrase is known to be empty.
/// A chance-based phrase or a derived cycle beyond the editor's bounded
/// preview can be silent at the cursor and still contain a later hit.
pub(super) fn node_notes_empty(
    project: &Project,
    node_id: Id,
    placement: Option<&Placement>,
) -> bool {
    if placement.is_some_and(|pl| pl.exceptions.iter().any(|e| !e.events.is_empty())) {
        return false;
    }
    if let Some(NodeBody::Notes { events, .. }) = project.node(node_id).map(|node| &node.body) {
        return events.is_empty();
    }
    let Some(period) = project
        .strictly_periodic_period(node_id)
        .filter(|&n| n <= material::MAX_LITERAL_STEPS as u64)
    else {
        return false;
    };
    let mut events = Vec::new();
    (0..period).all(|step| {
        cadence_core::evaluate::evaluate_notes_into(project, node_id, step as i64, &mut events)
            .is_ok()
            && events.is_empty()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Lane, Launchable, Node, NodeBody, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::{NoteEvent, Pitch};
    use cadence_core::rack::{RackPatch, RackZone};

    fn choose_octave(app: &mut crate::App, octave: i8) {
        let current = app.editor().note_octave();
        let key = if current < octave { ">" } else { "<" };
        for _ in 0..current.abs_diff(octave) {
            app.press_key(key).unwrap();
        }
        assert_eq!(app.editor().note_octave(), octave);
    }

    fn make_kit_rack(kit_name: &str, pads: &[(u8, &str)]) -> RackPatch {
        let zones = pads
            .iter()
            .enumerate()
            .map(|(i, &(midi, name))| {
                let mut z = RackZone::blank_sample((i + 1) as u16, name);
                z.low_midi = midi;
                z.high_midi = midi;
                z.root_midi = midi;
                z
            })
            .collect();
        RackPatch {
            kit_name: kit_name.into(),
            zones,
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        }
    }

    #[test]
    fn kit_default_octave_and_center_computes_pad_range_and_ignores_single_zone() {
        let mut project = Project::empty();
        let synth_id = 2;
        let kit_id = 3;
        project
            .racks
            .push(Rack::voice(synth_id, "Lead", RackPatch::default_synth()));
        project.racks.push(Rack::voice(
            kit_id,
            "TR-909 Synth",
            make_kit_rack(
                "TR-909 Synth",
                &[
                    (36, "Kick"),
                    (38, "Snare"),
                    (39, "Clap"),
                    (42, "CH"),
                    (46, "OH"),
                ],
            ),
        ));

        assert_eq!(kit_zone_layout(&project, synth_id), None);
        assert!(kit_zone_labels(&project, synth_id).is_empty());

        let layout = kit_zone_layout(&project, kit_id).unwrap();
        let (oct, center) = (layout.default_octave, layout.center_midi);
        assert_eq!(oct, 2, "C2 (MIDI 36) must map to keyboard octave 2");
        assert_eq!(center, 41, "midpoint of 36..=46 must be F2 (41)");

        let (lo, hi) = layout.empty_pitch_range();
        assert!(
            lo <= 36 && hi >= 46,
            "empty pitch range ({lo}..={hi}) must show C2 Kick through Bb2 OH"
        );
        assert_eq!(
            kit_zone_labels(&project, kit_id),
            vec![
                (36, "Kick".into()),
                (38, "Snare".into()),
                (39, "Clap".into()),
                (42, "CH".into()),
                (46, "OH".into()),
            ]
        );
    }

    #[test]
    fn empty_kit_node_auto_sets_octave_and_step_insert_snaps_only_when_out_of_range() {
        let mut project = Project::empty();
        let kit_id = 10;
        let wide_kit_id = 11;
        project.racks.push(Rack::voice(
            kit_id,
            "TR-909 Synth",
            make_kit_rack(
                "TR-909 Synth",
                &[
                    (36, "BD"),
                    (37, "SD"),
                    (38, "LT"),
                    (42, "CH"),
                    (43, "CP"),
                    (46, "OH"),
                ],
            ),
        ));
        project.racks.push(Rack::voice(
            wide_kit_id,
            "TR-808",
            make_kit_rack("TR-808", &[(36, "BD"), (42, "CH"), (48, "MC"), (51, "MA")]),
        ));
        let empty_node_id = 20;
        let nonempty_node_id = 21;
        let wide_node_id = 22;
        project.nodes.push(Node::named(
            empty_node_id,
            "Empty Drums",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        let filled = vec![NoteEvent::midi(0, 36)
            .with_velocity(Velocity::new(0.9).unwrap())
            .with_gate(NoteGate::new(0.5).unwrap())];
        project.nodes.push(Node::named(
            nonempty_node_id,
            "Kick Groove",
            NodeBody::Notes {
                length_steps: 16,
                events: filled.clone(),
            },
        ));
        project.nodes.push(Node::named(
            wide_node_id,
            "808 Groove",
            NodeBody::Notes {
                length_steps: 16,
                events: filled,
            },
        ));
        let mut kit_lane = Lane::new(30, "Drums", kit_id);
        kit_lane.launch.push(Launchable::new(empty_node_id));
        kit_lane.launch.push(Launchable::new(nonempty_node_id));
        project.lanes.push(kit_lane);
        let mut wide_lane = Lane::new(31, "808", wide_kit_id);
        wide_lane.launch.push(Launchable::new(wide_node_id));
        project.lanes.push(wide_lane);

        let mut app = App::new_in_memory(project, "kit-octave.json".into()).unwrap();
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(kit_id)))
            .unwrap();
        assert_eq!(app.editor().note_octave(), 4);

        // Selecting an empty Kit node immediately snaps keyboard octave to 2 (C2 Kick).
        app.view(crate::ViewOp::SelectNode {
            node: empty_node_id,
        })
        .unwrap();
        assert_eq!(app.editor().note_octave(), 2);

        // Painting a note at MIDI 36 writes C2 Kick immediately in modeless Studio mode.
        app.pointer_drag(crate::pointer::DragOp::PaintPatternNote {
            step: 0,
            midi: 36,
            gate: 0.9,
        })
        .unwrap();
        let NodeBody::Notes { events, .. } =
            &app.document().project().node(empty_node_id).unwrap().body
        else {
            panic!("expected Notes");
        };
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].step, 0);
        assert_eq!(events[0].pitch, Pitch::Midi(36));

        // Selecting a non-empty Kit node preserves existing octave when not empty,
        // while syncing explicitly onto kit range snaps octave 4 down to 2.
        app.studio(StudioCommand::ToggleJam).unwrap();
        choose_octave(&mut app, 4);
        app.studio(StudioCommand::LeaveJam).unwrap();
        app.view(crate::ViewOp::SelectNode {
            node: nonempty_node_id,
        })
        .unwrap();
        assert_eq!(app.editor().note_octave(), 4);
        app.studio(StudioCommand::ToggleJam).unwrap();
        app.studio(StudioCommand::LeaveJam).unwrap();
        assert_eq!(app.editor().note_octave(), 2);

        // On TR-808 (36..=51), octave 3 (48..=59) overlaps the kit range and is preserved.
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(wide_kit_id)))
            .unwrap();
        app.view(crate::ViewOp::SelectNode { node: wide_node_id })
            .unwrap();
        app.studio(StudioCommand::ToggleJam).unwrap();
        choose_octave(&mut app, 3);
        app.studio(StudioCommand::LeaveJam).unwrap();
        app.studio(StudioCommand::ToggleJam).unwrap();
        app.studio(StudioCommand::LeaveJam).unwrap();
        assert_eq!(app.editor().note_octave(), 3);
    }

    #[test]
    fn late_derived_kit_hits_keep_the_current_octave() {
        let mut project = Project::empty();
        project.racks.push(Rack::voice(
            1,
            "Kit",
            make_kit_rack("Kit", &[(36, "Kick"), (38, "Snare")]),
        ));
        let mut lane = Lane::new(2, "Drums", 1);
        for (id, events) in [(3, vec![NoteEvent::midi(95, 38)]), (5, vec![])] {
            project.nodes.push(Node::named(
                id,
                format!("Notes {id}"),
                NodeBody::Notes {
                    length_steps: 96,
                    events,
                },
            ));
            project.nodes.push(Node::named(
                id + 1,
                format!("Derived {id}"),
                NodeBody::Apply {
                    op: TransformOp::Velocity { scale: 0.9 },
                    bypassed: false,
                    main: id,
                    side: Vec::new(),
                },
            ));
            lane.launch.push(Launchable::new(id + 1));
        }
        for (id, op) in [
            (
                7,
                TransformOp::Chance {
                    probability: 0.3,
                    seed: 5,
                },
            ),
            (8, TransformOp::TimeScale { num: 1, den: 16 }),
        ] {
            project.nodes.push(Node::named(
                id,
                format!("Uncertain {id}"),
                NodeBody::Apply {
                    op,
                    main: 3,
                    bypassed: false,
                    side: Vec::new(),
                },
            ));
            lane.launch.push(Launchable::new(id));
        }
        project.lanes.push(lane);
        let mut app = App::new_in_memory(project, "kit-clock.json".into()).unwrap();
        app.studio(StudioCommand::ToggleJam).unwrap();
        choose_octave(&mut app, 4);
        app.studio(StudioCommand::LeaveJam).unwrap();
        for node in [4, 7, 8] {
            app.view(crate::ViewOp::SelectNode { node }).unwrap();
            assert_eq!(app.editor().note_octave(), 4);
        }
        app.view(crate::ViewOp::SelectNode { node: 6 }).unwrap();
        assert_eq!(app.editor().note_octave(), 2);
    }

    #[test]
    fn composition_graph_focus_drives_active_track_rack_and_workflow_context() {
        let mut app = App::new_in_memory(Project::demo(), "comp-graph-focus.json".into()).unwrap();
        app.press_keys(["g", "e", "2", "v", "e"]).unwrap();
        assert_eq!(
            app.editor().workspace().graph().mode(),
            GraphMode::Composition
        );

        let target_rack = app.document().project().voice_racks().nth(1).unwrap().id;
        crate::pointer::choose_graph(&mut app, crate::view::CompositionTarget::Rack(target_rack));

        assert_eq!(
            app.editor()
                .workspace()
                .focused_graph_entity(app.document().project()),
            Some(crate::view::GraphTarget::Rack(RackRef::Rack(target_rack)))
        );
        assert_eq!(
            app.editor()
                .workspace()
                .active_track_rack(app.document().project()),
            Some(RackRef::Rack(target_rack))
        );
        assert_eq!(
            app.editor()
                .workflow_context(app.playback(), app.assets())
                .rack,
            Some(RackRef::Rack(target_rack))
        );
    }

    #[test]
    fn placement_audition_uses_lane_rack_rather_than_selected_rack() {
        let mut app = App::new_in_memory(Project::demo(), "place-audition.json".into()).unwrap();
        let lane0 = &app.document().project().lanes[0];
        let lane0_rack = lane0.rack;
        let pl0_id = lane0.placements[0].id;
        let other_rack = app
            .document()
            .project()
            .voice_racks()
            .find(|r| r.id != lane0_rack)
            .expect("second demo voice rack")
            .id;

        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(other_rack)))
            .unwrap();
        app.studio(crate::StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        let block = app.document().project().placement(pl0_id).unwrap();
        app.view(crate::Cursor::Score(
            Some(block.0.id),
            block.1.start_step as u32,
        ))
        .unwrap();
        app.press_key("a").unwrap();
        let aud = app
            .playback()
            .performance()
            .audition
            .expect("audition started");
        assert_eq!(
            aud.rack, lane0_rack,
            "placement_audition must audition on placement's lane.rack, not selected_rack"
        );
    }
}
