//! Song-time event inspection and navigation; no authored material is created.
use super::*;
use cadence_core::arrangement_view::{
    self, ArrangementInspection, ArrangementNote, ArrangementProjection, ArrangementRequest,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrangeView {
    #[default]
    Placements,
    Overview,
    Roll,
}
impl ArrangeView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Placements => "Placements",
            Self::Overview => "Evaluated overview",
            Self::Roll => "Lane roll",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventSourceView {
    pub node: Id,
    pub name: String,
    pub kind: String,
    pub step: usize,
    pub period: usize,
    pub role: String,
    pub value: String,
    pub depth: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EventInspectionView {
    pub event: Option<ArrangementNote>,
    pub event_note_name: Option<String>,
    pub sources: Vec<EventSourceView>,
    pub selected: usize,
    pub scroll_offset: Option<usize>,
    pub summary: Vec<String>,
    pub error: Option<String>,
}

/// A visible row in Arrange after collapsing any folded shared-rack lane groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArrangeVisibleGroup {
    pub primary_lane_id: Id,
    pub primary_lane_index: usize,
    pub lane_ids: Vec<Id>,
    pub folded_rack: Option<Id>,
}

impl App {
    pub(crate) fn arrange_visible_groups(&self) -> Vec<ArrangeVisibleGroup> {
        self.arrange_ui().visible_groups(self.project())
    }

    pub fn toggle_fold_shared_lanes(&mut self) -> Result<Outcome> {
        let owners = self.owners();
        let (message, changed_lane) = owners.workspace.toggle_score_fold(owners.doc.project());
        if changed_lane {
            self.select_at_cursor();
        }
        self.set_status(message);
        Ok(Outcome::default())
    }

    /// Silence (or toggle off silence on) the selected Arrange lane over the highlighted block,
    /// covering section, or current bar.
    pub(crate) fn silence_lane_at_cursor(&mut self) -> Result<Outcome> {
        let Some(lane) = self.selected_lane() else {
            self.set_status("Create a lane first");
            return Ok(Outcome::default());
        };
        let step = self.workspace().arrange().step;
        let project = self.doc().project();
        let sheets = project.sheets();
        let (start_step, length_steps) = if let Some(played) = sheets.at(lane, u64::from(step)) {
            match &played.kind {
                cadence_core::material::PlayedKind::Silence {
                    id,
                    start_step,
                    length_steps,
                } => {
                    if *start_step < 0 {
                        return self.delete_placement(*id);
                    }
                    (*start_step as u32, *length_steps)
                }
                cadence_core::material::PlayedKind::Play(_) => {
                    if played.instance.is_some() {
                        (played.from, (played.until - played.from).max(1))
                    } else if let Some(sec) = self.section_at_cursor() {
                        let from = played.from.max(sec.start_step);
                        let until = played.until.min(sec.end_step());
                        if until > from {
                            (from, until - from)
                        } else {
                            (sec.start_step, sec.length_steps)
                        }
                    } else {
                        (played.from, (played.until - played.from).max(1))
                    }
                }
            }
        } else if let Some(sec) = self.section_at_cursor() {
            (sec.start_step, sec.length_steps)
        } else {
            let span = self.doc().project().bar_map().bar_at_step(u64::from(step));
            (span.start_step as u32, span.length_steps)
        };
        self.apply_silence_lane(lane, start_step, length_steps, None, None)
    }

    /// Resolve the active [`ChainSite`] (if any) from the currently focused deck/selection.
    pub(crate) fn active_chain_site(&self) -> Option<ChainSite> {
        if self.deck_focused() {
            if let Some(ControlTarget::Chain { site, .. }) =
                self.selected_control().map(|c| c.target)
            {
                return Some(site);
            }
        }
        if self.arrange_canvas_focused() {
            if let Some(id) = self.selected_placement() {
                if self.placement(id).is_some() {
                    return Some(ChainSite::Placement(id));
                }
            }
        }
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(crate::workspace::BankSlot {
                entry: Some(_),
                lane,
                slot_index,
                ..
            }) = self.bank_slot()
            {
                return Some(ChainSite::Launch {
                    lane,
                    slot: slot_index,
                });
            }
        }
        if let Some(node_id) = self.selected_node() {
            if let Some(pid) = self
                .selected_placement()
                .filter(|&pid| self.placement(pid).is_some_and(|(_, p)| p.node == node_id))
            {
                return Some(ChainSite::Placement(pid));
            }
            if let Ok(site) = self.sole_reader_site(node_id) {
                return Some(site);
            }
        }
        None
    }

    /// Open the transform wrap/derive form for the active context across Arrange, Bank,
    /// Pattern, Lane detail, or Placement detail.
    pub(crate) fn wrap_active_target(&mut self) -> Result<Outcome> {
        if let Some(site) = self.active_chain_site() {
            return self.begin_wrap(site);
        }
        if self.arrange_canvas_focused()
            && self
                .selected_placement()
                .and_then(|id| self.block(id))
                .is_some_and(|b| b.is_silence())
        {
            bail!("Cannot wrap a silence block with a transform");
        }
        if let Some(node_id) = self.selected_node() {
            return self.begin_authoring(Draft::derive(Some(node_id)));
        }
        bail!("Select a placement, launch slot, or node to wrap")
    }

    /// Resolve the active node targeted by Rhythm/Contour extraction or Vary/Detach from the current deck.
    pub(crate) fn active_node_for_extract(&self) -> Option<Id> {
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(entry) = self.bank_slot().and_then(|slot| slot.entry) {
                return Some(entry.node);
            }
        }
        self.selected_node()
    }

    pub fn evaluated_arrange_canvas(&self) -> bool {
        self.arrange_canvas_focused() && self.workspace().arrange().view != ArrangeView::Placements
    }
    pub fn is_arrangement_inspection(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(crate::state::ActiveOverlay::ArrangementInspect)
        )
    }
    pub fn arrange_page_steps(&self) -> usize {
        if let Some(steps) = self.workspace().score_state().page_steps {
            return steps.clamp(1, arrangement_view::MAX_VISIBLE_STEPS);
        }
        let project = self.doc().project();
        let visible_bars = self.arrange_visible_bars();
        let bar_map = project.bar_map();
        let cur_bar = bar_map
            .bar_at_step(u64::from(self.workspace().arrange().step))
            .bar;
        let start_bar = cur_bar.min(project.bars.get().saturating_sub(visible_bars));
        let end_bar = (start_bar + visible_bars).min(project.bars.get());
        let span = bar_map
            .bar_start(end_bar)
            .saturating_sub(bar_map.bar_start(start_bar)) as usize;
        span.clamp(1, arrangement_view::MAX_VISIBLE_STEPS)
    }
    pub fn set_arrange_page_size(&mut self, steps: usize) {
        self.workspace_mut().set_score_page_steps(steps);
    }
    pub fn arrangement_projection(
        &self,
        start: u32,
        count: usize,
        lane: Option<Id>,
    ) -> Result<ArrangementProjection> {
        arrangement_view::arrangement_notes(
            self.doc().project(),
            self.doc().compiled(),
            self.doc().flags(),
            ArrangementRequest {
                start_step: start,
                step_count: count,
                lane,
            },
        )
    }
    /// Resolve against the current compiled revision, never a cached note payload.
    pub fn selected_arrangement_event(&self) -> Option<ArrangementNote> {
        self.arrange_ui().selected_event(self.doc())
    }

    pub(super) fn set_arrange_view(&mut self, view: ArrangeView) -> Result<Outcome> {
        let selected = self.workspace().arrange().event;
        self.show_workspace(Workspace::Arrange);
        if matches!(
            self.overlays().top(),
            Some(crate::state::ActiveOverlay::Radial(_))
        ) {
            self.close_radial();
        }
        self.input_mut().enter_studio();
        self.workspace_mut().set_score_view(view, selected);
        let owners = self.owners();
        owners.workspace.repair_score_event(owners.doc);
        self.set_status(format!("Score · {}", view.label()));
        Ok(Outcome::default())
    }
    pub(super) fn select_arrangement_event(&mut self, key: EventKey) -> Result<Outcome> {
        let note = arrangement_view::event_by_key(
            self.doc().project(),
            self.doc().compiled(),
            self.doc().flags(),
            key,
        )?
        .context("Scheduled event no longer exists")?;
        self.suspend_follow();
        self.show_workspace(Workspace::Arrange);
        self.workspace_mut().jump_to_event(&note);
        self.sync_mixer_scroll();
        self.follow_deck();
        let bar_map = self.doc().project().bar_map();
        let span = bar_map.bar_at_step(u64::from(key.song_step));
        self.set_status(format!(
            "{} at bar {} · step {}",
            cadence_core::music::note_name(note.midi),
            span.bar + 1,
            u64::from(key.song_step) - span.start_step + 1
        ));
        Ok(Outcome::default())
    }
    /// An incoming gate may belong to a different placement than the cursor.
    fn set_arrangement_event_context(&mut self, note: &ArrangementNote) {
        self.workspace_mut().select_event(note);
        self.sync_mixer_scroll();
        self.follow_deck();
    }
    pub(super) fn open_arrangement_inspection(&mut self) -> Result<Outcome> {
        let note = self
            .selected_arrangement_event()
            .context("No scheduled note at this song position")?;
        self.workspace_mut().begin_inspection(note.key);
        self.open_sheet_overlay(crate::state::ActiveOverlay::ArrangementInspect);
        Ok(self.release_held())
    }
    pub(super) fn inspect_arrangement_key(&self, key: EventKey) -> Result<ArrangementInspection> {
        self.workspace().inspect_arrangement_key(self.doc(), key)
    }
    pub fn arrangement_inspection(&self) -> Option<EventInspectionView> {
        if !self.is_arrangement_inspection() {
            return None;
        }
        let inspection = self
            .workspace()
            .arrange()
            .event
            .context("Selected event is no longer present in this revision")
            .and_then(|key| self.inspect_arrangement_key(key));
        let inspection = match inspection {
            Ok(value) => value,
            Err(error) => {
                return Some(EventInspectionView {
                    event: None,
                    event_note_name: None,
                    sources: Vec::new(),
                    selected: 0,
                    scroll_offset: None,
                    summary: Vec::new(),
                    error: Some(format!("{error:#}")),
                })
            }
        };
        let note = &inspection.note;
        let lane = self.lane(note.lane)?;
        let node = self.node(note.node)?;
        let rack = self.rack(note.rack)?;
        // The placement that made the note, on whichever sheet it lies: the song's own, a
        // section's block or an instance's.
        let sheets = self.doc().project().sheets();
        let placement = sheets
            .at(note.lane, u64::from(note.key.song_step))
            .and_then(|played| played.as_play())
            .filter(|p| p.id == note.key.placement)?;
        let sources: Vec<_> = inspection
            .sources
            .into_iter()
            .map(|source| {
                let src_node = self.node(source.node).expect("validated source inspection");
                let role = format!(
                    "{}{}{}",
                    source.role,
                    if source.displaced {
                        " · underlying / replaced locally"
                    } else {
                        ""
                    },
                    if source.reference_only {
                        " · shared reference"
                    } else {
                        ""
                    }
                );
                EventSourceView {
                    node: source.node,
                    name: src_node.display_name(),
                    kind: kind_label(&src_node.body).into(),
                    step: source.step,
                    period: source.period,
                    role,
                    depth: source.depth,
                    value: match source.value {
                        NodeValue::Notes(events) if events.is_empty() => "rest".into(),
                        NodeValue::Notes(events) => {
                            let ev = &events[0];
                            format!(
                                "{} · {:.0}% · gate {:.2}{}{}",
                                match ev.pitch {
                                    cadence_core::music::Pitch::Degree { degree, .. } => {
                                        format!("degree {degree}")
                                    }
                                    cadence_core::music::Pitch::Midi(midi) => {
                                        format!("fixed {}", cadence_core::music::note_name(midi))
                                    }
                                },
                                ev.velocity.as_f32() * 100.0,
                                ev.gate.as_f32(),
                                if ev.chord.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · +{} chord tones", ev.chord.len())
                                },
                                if events.len() > 1 {
                                    format!(" · +{} sub-events", events.len() - 1)
                                } else {
                                    String::new()
                                }
                            )
                        }
                        NodeValue::Rhythm(hit) => if hit { "hit" } else { "rest" }.into(),
                        NodeValue::Value(value) => format!("{value:.3}"),
                    },
                }
            })
            .collect();
        let voice_transpose =
            lane.voice.transpose.unwrap_or(0) + placement.voice.transpose.unwrap_or(0);
        let voice_dynamics =
            lane.voice.dynamics.unwrap_or(1.0) * placement.voice.dynamics.unwrap_or(1.0);
        let summary = vec![
            format!(
                "{} · MIDI {} · velocity {:.0}% · gate {:.2} steps · chord tone {}",
                cadence_core::music::note_name(note.midi),
                note.midi,
                note.velocity * 100.0,
                note.gate,
                note.key.tone + 1
            ),
            {
                let pos = self
                    .doc()
                    .project()
                    .bar_map()
                    .format_pos(u64::from(note.key.song_step));
                format!(
                    "Song {pos} · offset {} · lane {}",
                    note.key.song_step, lane.name
                )
            },
            {
                // The clock as written: a section's block names the section's clock.
                let (phase, offset_steps) = self.block(placement.id).map_or(
                    (placement.phase.label().to_string(), placement.offset_steps),
                    |block| {
                        (
                            block.phase().unwrap_or(placement.phase).label().to_string(),
                            block.offset_steps().unwrap_or(placement.offset_steps),
                        )
                    },
                );
                format!(
                    "Placement #{} · local offset {} · {phase} phase {offset_steps:+} steps · context {}",
                    placement.id,
                    note.local_step,
                    placement.context.label()
                )
            },
            format!(
                "{} → {} → {} · voice {:+} st / {:.0}%",
                node.display_name(),
                rack.name,
                self.rack_name(rack.out.output),
                voice_transpose,
                voice_dynamics * 100.0
            ),
            format!(
                "Source clock {} · {}{}",
                note.pattern_time,
                if note.local_exception {
                    "LOCAL EXCEPTION · underlying sources are displaced"
                } else {
                    "retained source result"
                },
                if note.rack_muted {
                    " · Sound Rack muted"
                } else {
                    ""
                }
            ),
            "Scheduled note/gate; audio envelopes and effect tails can last beyond this range"
                .into(),
        ];
        let event_note_name = Some(cadence_core::music::note_name(inspection.note.midi));
        Some(EventInspectionView {
            event: Some(inspection.note),
            event_note_name,
            selected: self
                .workspace()
                .arrange()
                .source_cursor
                .min(sources.len().saturating_sub(1)),
            scroll_offset: self.workspace().arrange().inspect_scroll_offset,
            sources,
            summary,
            error: None,
        })
    }
    pub(super) fn handle_arrangement_inspection(&mut self, key: KeyEvent) -> Result<Outcome> {
        use crate::commands::dialog::ProvenanceAction;
        let Some(action) = ProvenanceAction::resolve(key) else {
            return Ok(Outcome::default());
        };
        self.run_provenance_action(action)
    }

    pub(crate) fn run_provenance_action(
        &mut self,
        action: crate::commands::dialog::ProvenanceAction,
    ) -> Result<Outcome> {
        use crate::commands::dialog::ProvenanceAction::*;
        match action {
            Close => {
                self.overlays_mut().close_inspection();
            }
            Previous | Next => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                let delta = if action == Next { 1 } else { -1 };
                let next = self.arrange_ui().source_cursor.saturating_add_signed(delta);
                self.workspace_mut().select_source_row(next, count);
            }
            Source => return self.follow_arrangement_source(),
            Local => return self.follow_arrangement_local(),
            Rack => return self.follow_arrangement_rack(),
            TogglePlay => return self.apply_play(!self.session().performance().playing),
        }
        Ok(Outcome::default())
    }

    fn inspected_arrangement_event(&self) -> Result<ArrangementNote> {
        let key = self
            .workspace()
            .arrange()
            .event
            .context("Selected event is no longer present")?;
        arrangement_view::event_by_key(
            self.doc().project(),
            self.doc().compiled(),
            self.doc().flags(),
            key,
        )?
        .context("Scheduled event no longer exists")
    }
    fn follow_arrangement_source(&mut self) -> Result<Outcome> {
        let view = self
            .arrangement_inspection()
            .context("Open event provenance first")?;
        let source = view
            .sources
            .get(view.selected)
            .context("No source available for this event")?
            .clone();
        let note = self.inspected_arrangement_event()?;
        self.push_back();
        self.suspend_follow();
        self.overlays_mut().close_inspection();
        self.set_arrangement_event_context(&note);
        self.workspace_mut().select_node(Some(source.node));
        self.show_workspace(Workspace::Pattern);
        self.workspace_mut()
            .set_pattern_scope(EditScope::Definition);
        self.set_cursor(source.step);
        self.workspace_mut().clear_material_query();
        self.set_status(format!(
            "{} · source offset {} / step {}",
            source.name,
            source.step,
            source.step + 1
        ));
        Ok(Outcome::default())
    }
    fn follow_arrangement_local(&mut self) -> Result<Outcome> {
        let note = self.inspected_arrangement_event()?;
        self.push_back();
        self.suspend_follow();
        self.overlays_mut().close_inspection();
        self.set_arrangement_event_context(&note);
        self.show_workspace(Workspace::Pattern);
        self.workspace_mut()
            .set_pattern_scope(EditScope::Placement(note.key.placement));
        self.set_cursor(note.local_step as usize);
        self.set_status("Placement-local occurrence · underlying node stays unchanged");
        Ok(Outcome::default())
    }
    fn follow_arrangement_rack(&mut self) -> Result<Outcome> {
        let note = self.inspected_arrangement_event()?;
        self.push_back();
        self.overlays_mut().close_inspection();
        self.set_arrangement_event_context(&note);
        self.show_detail(Detail::Rack(RackRef::Rack(note.rack)));
        Ok(Outcome::default())
    }

    /// Resolve a bar-aligned `(start_step, length_steps)` span for zero-modal placement creation
    /// at `step` on the arrangement timeline.
    fn resolve_quick_placement_span(&self, step: u32) -> (u32, u32) {
        let project = self.doc().project();
        let span = project.bar_map().bar_at_step(u64::from(step));
        let bar_start = span.start_step as u32;
        let bar_len = span.length_steps.max(1);
        if let Some((inst, sec)) = project.instance_at(u64::from(bar_start)) {
            let sec_end = inst.start_step.saturating_add(sec.length_steps);
            let remaining = sec_end.saturating_sub(bar_start);
            let clamped = remaining.min(bar_len.saturating_mul(4)).max(bar_len);
            (bar_start, clamped)
        } else {
            (bar_start, bar_len)
        }
    }

    /// Directly create a fresh bar-length `Notes` material and place it on `lane_id` at the bar
    /// containing `step` in one atomic undo commit, focusing it in the Pattern Lens.
    pub(crate) fn create_and_place_pattern_on_lane(
        &mut self,
        lane_id: Id,
        step: u32,
    ) -> Result<Outcome> {
        let lane_name = self.lane(lane_id).context("Lane missing")?.name.clone();
        let (start_step, length_steps) = self.resolve_quick_placement_span(step);
        let length_steps_node = self
            .doc()
            .project()
            .time_signature_at(u64::from(start_step))
            .steps_per_bar()
            .max(1) as u32;
        let name = crate::unique_name_in(
            &format!("{lane_name} clip"),
            self.doc().project().nodes.iter().filter_map(Node::name_str),
        );
        let ids = self.doc().fresh_ids(2)?;
        let (node_id, placement_id) = (ids[0], ids[1]);
        let placement = Placement {
            id: placement_id,
            node: node_id,
            start_step: start_step as i32,
            length_steps,
            phase: PhaseMode::Song,
            offset_steps: 0,
            context: ContextMode::Follow,
            voice: VoiceSlots::default(),
            exceptions: Vec::new(),
        };
        let mut out = self.commit_by_id(
            vec![
                Edit::PutNode {
                    node: Node::named(
                        node_id,
                        name.clone(),
                        NodeBody::Notes {
                            length_steps: length_steps_node,
                            events: Vec::new(),
                        },
                    ),
                },
                Edit::PutPlacement {
                    lane: lane_id,
                    placement,
                },
            ],
            format!("Created and placed '{name}' on '{lane_name}'"),
        )?;
        if let Some(pat_tile) = self.find_follow_tile(layout::DeckKind::Pattern) {
            self.focus_tile(pat_tile);
        } else {
            self.show_workspace(Workspace::Pattern);
        }
        let owners = self.owners();
        owners
            .workspace
            .focus_score_block(owners.doc.project(), placement_id, start_step)?;
        self.workspace_mut()
            .sync_unpinned_focused_pattern_target(node_id);
        self.workspace_mut().begin_material(EditScope::Definition);
        // Align the transport playhead to the snapped start of the newly created clip
        // instead of leaving it stranded at the first click's sub-bar step.
        if let Ok(cue_out) =
            self.cue_song(start_step as usize, self.session().performance().playing)
        {
            out.transport.extend(cue_out.transport);
        }
        self.sync_kit_octave_for_node(node_id, EditScope::Definition, true);
        self.sync_view();
        self.set_status(format!("Created '{name}' on '{lane_name}'"));
        Ok(out)
    }

    /// Directly place an existing `Notes` material `node_id` onto `lane_id` at the bar containing
    /// `step` in one atomic undo commit.
    pub(crate) fn place_existing_node_on_lane(
        &mut self,
        lane_id: Id,
        node_id: Id,
        step: u32,
    ) -> Result<Outcome> {
        let lane_name = self.lane(lane_id).context("Lane missing")?.name.clone();
        let node_name = self
            .node(node_id)
            .context("Material node missing")?
            .display_name();
        let (start_step, length_steps) = self.resolve_quick_placement_span(step);
        let ids = self.doc().fresh_ids(1)?;
        let placement_id = ids[0];
        let placement = Placement {
            id: placement_id,
            node: node_id,
            start_step: start_step as i32,
            length_steps,
            phase: PhaseMode::Song,
            offset_steps: 0,
            context: ContextMode::Follow,
            voice: VoiceSlots::default(),
            exceptions: Vec::new(),
        };
        let out = self.commit(
            vec![Edit::PutPlacement {
                lane: lane_id,
                placement,
            }],
            format!("Placed '{node_name}' on '{lane_name}'"),
        )?;
        let owners = self.owners();
        owners
            .workspace
            .focus_score_block(owners.doc.project(), placement_id, start_step)?;
        self.sync_view();
        self.set_status(format!("Placed '{node_name}' on '{lane_name}'"));
        Ok(out)
    }

    /// Directly add a new starter Synth Voice Rack + Arrangement Lane in one atomic
    /// undo commit (zero-modal `+ Lane` action).
    pub(crate) fn quick_add_lane(&mut self) -> Result<Outcome> {
        let project = self.doc().project();
        ensure!(
            project.lanes.len() < cadence_core::material::MAX_LANES,
            "Lane limit reached ({})",
            cadence_core::material::MAX_LANES
        );
        ensure!(
            project.voice_rack_count() < cadence_core::mixer::MAX_VOICE_RACKS,
            "Voice Rack limit reached ({})",
            cadence_core::mixer::MAX_VOICE_RACKS
        );
        let base_idx = project.lanes.len() + 1;
        let lane_name = crate::unique_name_in(
            &format!("Track {base_idx}"),
            project.lanes.iter().map(|l| l.name.as_str()),
        );
        let rack_name = crate::unique_name_in(
            &format!("{lane_name} Synth"),
            project.racks.iter().map(|r| r.name.as_str()),
        );
        let ids = self.doc().fresh_ids(2)?;
        let (rack_id, lane_id) = (ids[0], ids[1]);
        let voice =
            cadence_core::rack::RackPatch::from_template(cadence_core::rack::RackTemplate::Synth);
        let had_no_voice_racks = self.doc().project().voice_rack_count() == 0;
        let out = self.commit(
            vec![
                Edit::CreateRack {
                    rack: cadence_core::mixer::Rack::voice(rack_id, rack_name, voice),
                },
                Edit::PutLane {
                    lane: Lane {
                        id: lane_id,
                        name: lane_name.clone(),
                        rack: rack_id,
                        voice: VoiceSlots::default(),
                        launch: Vec::new(),
                        placements: Vec::new(),
                    },
                },
            ],
            format!("Added lane '{lane_name}'"),
        )?;
        self.workspace_mut().select_lane(Some(lane_id));
        self.set_selected_rack(RackRef::Rack(rack_id));
        self.workspace_mut().select_placement(None);
        if had_no_voice_racks {
            self.workspace_mut()
                .promote_created_rack(RackRef::Rack(rack_id));
        }
        self.sync_view();
        self.set_status(format!(
            "Added '{lane_name}' · Double-click lane to create a pattern"
        ));
        Ok(out)
    }

    fn find_follow_tile(&self, kind: layout::DeckKind) -> Option<layout::TileId> {
        self.layout()
            .visible()
            .into_iter()
            .find(|&id| {
                self.layout().deck(id).is_some_and(|d| d.kind == kind)
                    && !self.layout().is_pinned(id)
            })
            .or_else(|| {
                self.layout()
                    .visible()
                    .into_iter()
                    .find(|&id| self.layout().deck(id).is_some_and(|d| d.kind == kind))
            })
    }
}
