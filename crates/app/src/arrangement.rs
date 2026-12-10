//! Song-time event inspection and navigation; no authored material is created.
use super::*;
use cadence_core::arrangement_view::{
    self, ArrangementInspection, ArrangementNote, ArrangementProjection, ArrangementRequest,
};

pub(super) struct CachedArrangementInspection {
    revision: u64,
    key: EventKey,
    flags: LiveFlags,
    result: std::result::Result<ArrangementInspection, String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// A visible row in Arrange after collapsing any folded shared-instrument lane groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArrangeVisibleGroup {
    pub primary_lane_id: Id,
    pub primary_lane_index: usize,
    pub lane_ids: Vec<Id>,
    pub folded_instrument: Option<Id>,
}

impl App {
    /// Instrument(s) played by `lane` (each lane owns one instrument directly).
    pub(crate) fn lane_instruments(&self, lane: &Lane) -> Vec<Id> {
        vec![lane.instrument]
    }

    /// All lane IDs in `project.lanes` that play `instrument`.
    pub(crate) fn shared_instrument_lanes(&self, instrument: Id) -> Vec<Id> {
        self.doc
            .project()
            .lanes
            .iter()
            .filter(|lane| lane.instrument == instrument)
            .map(|lane| lane.id)
            .collect()
    }

    /// Visible Arrange lane rows after collapsing any folded shared-instrument groups.
    pub(crate) fn arrange_visible_groups(&self) -> Vec<ArrangeVisibleGroup> {
        let project = self.doc.project();
        let mut groups: Vec<ArrangeVisibleGroup> = Vec::with_capacity(project.lanes.len());
        for (index, lane) in project.lanes.iter().enumerate() {
            let inst_id = lane.instrument;
            let folded = self.arrange_ui.folded_instruments.contains(&inst_id)
                && self.shared_instrument_lanes(inst_id).len() >= 2;
            if folded {
                if let Some(existing) = groups
                    .iter_mut()
                    .find(|g| g.folded_instrument == Some(inst_id))
                {
                    existing.lane_ids.push(lane.id);
                    continue;
                }
                groups.push(ArrangeVisibleGroup {
                    primary_lane_id: lane.id,
                    primary_lane_index: index,
                    lane_ids: vec![lane.id],
                    folded_instrument: Some(inst_id),
                });
            } else {
                groups.push(ArrangeVisibleGroup {
                    primary_lane_id: lane.id,
                    primary_lane_index: index,
                    lane_ids: vec![lane.id],
                    folded_instrument: None,
                });
            }
        }
        for group in &mut groups {
            if group.lane_ids.len() < 2 {
                group.folded_instrument = None;
            }
        }
        groups
    }

    /// Toggle folding for the cursor lane's shared instrument when `>= 2` lanes share it.
    pub fn toggle_fold_shared_lanes(&mut self) -> Result<Outcome> {
        let Some(lane_id) = self.selected_lane else {
            self.status = "Create a lane first".into();
            return Ok(Outcome::default());
        };
        let Some(lane) = self.lane(lane_id).cloned() else {
            self.status = "Selected lane missing".into();
            return Ok(Outcome::default());
        };
        let inst_id = lane.instrument;
        let inst_name = self
            .instrument(inst_id)
            .map_or("Instrument", |i| i.name.as_str())
            .to_string();
        if self.arrange_ui.folded_instruments.contains(&inst_id) {
            self.arrange_ui.folded_instruments.remove(&inst_id);
            let count = self.shared_instrument_lanes(inst_id).len();
            self.status = format!("Unfolded {inst_name} ({count} lanes)");
            return Ok(Outcome::default());
        }
        let shared = self.shared_instrument_lanes(inst_id);
        if shared.len() >= 2 {
            self.arrange_ui.folded_instruments.insert(inst_id);
            if let Some(&first_lane) = shared.first() {
                self.selected_lane = Some(first_lane);
                self.select_at_cursor();
            }
            self.status = format!(
                "Folded {} lanes sharing {inst_name} · f unfolds",
                shared.len()
            );
            return Ok(Outcome::default());
        }
        self.status = format!(
            "'{inst_name}' is only played by '{}' · fold requires 2+ lanes sharing an instrument",
            lane.name
        );
        Ok(Outcome::default())
    }

    /// Silence (or toggle off silence on) the selected Arrange lane over the highlighted block,
    /// covering section, or current bar.
    pub(crate) fn silence_lane_at_cursor(&mut self) -> Result<Outcome> {
        let Some(lane) = self.selected_lane else {
            self.status = "Create a lane first".into();
            return Ok(Outcome::default());
        };
        let step = self.arrange_ui.step;
        let project = self.doc.project();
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
            let span = self.doc.project().bar_map().bar_at_step(u64::from(step));
            (span.start_step as u32, span.length_steps)
        };
        self.apply(Action::SilenceLane {
            lane,
            start_step,
            length_steps,
            section: None,
            instance: None,
        })
    }

    /// Resolve the active [`ChainSite`] (if any) from the currently focused deck/selection.
    pub(crate) fn active_chain_site(&self) -> Option<ChainSite> {
        if self.deck_focused() {
            if let Some(ControlTarget::Chain { site, .. }) =
                self.selected_control().map(|c| c.target)
            {
                return Some(site);
            }
            match self.detail {
                Detail::Placement(id) => {
                    return self.placement(id).map(|_| ChainSite::Placement(id));
                }
                Detail::Lane(lane_id) => {
                    if let Some(pid) = self
                        .selected_placement
                        .filter(|&pid| self.placement(pid).is_some_and(|(l, _)| l.id == lane_id))
                    {
                        return Some(ChainSite::Placement(pid));
                    }
                    if self.lane(lane_id).is_some_and(|l| !l.launch.is_empty()) {
                        return Some(ChainSite::Launch {
                            lane: lane_id,
                            slot: 0,
                        });
                    }
                    if let Some(pl) = self.lane(lane_id).and_then(|l| l.placements.first()) {
                        return Some(ChainSite::Placement(pl.id));
                    }
                }
                _ => {}
            }
        }
        if self.arrange_canvas_focused() {
            if let Some(id) = self.selected_placement {
                if self.placement(id).is_some() {
                    return Some(ChainSite::Placement(id));
                }
            }
        }
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(lane) = self.doc.project().lanes.get(self.view_state.bank_lane_idx) {
                if self.view_state.bank_launch_idx < lane.launch.len() {
                    return Some(ChainSite::Launch {
                        lane: lane.id,
                        slot: self.view_state.bank_launch_idx,
                    });
                }
            }
        }
        if let Some(node_id) = self.selected_node {
            if let Some(pid) = self
                .selected_placement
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
                .selected_placement
                .and_then(|id| self.block(id))
                .is_some_and(|b| b.is_silence())
        {
            bail!("Cannot wrap a silence block with a transform");
        }
        if let Some(node_id) = self.selected_node {
            return self.begin_authoring(Draft::derive(Some(node_id)));
        }
        bail!("Select a placement, launch slot, or node to wrap")
    }

    /// Resolve the active node targeted by Rhythm/Contour extraction or Vary/Detach from the current deck.
    pub(crate) fn active_node_for_extract(&self) -> Option<Id> {
        if self.deck_focused() {
            match self.detail {
                Detail::Placement(id) => {
                    return self.placement(id).map(|(_, pl)| pl.node);
                }
                Detail::Lane(lane_id) => {
                    if let Some(ControlTarget::Chain { node, .. } | ControlTarget::Node(node)) =
                        self.selected_control().map(|c| c.target)
                    {
                        return Some(node);
                    }
                    if let Some(lane) = self.lane(lane_id) {
                        if let Some(entry) = lane.launch.first() {
                            return Some(entry.node);
                        }
                        if let Some(pl) = lane.placements.first() {
                            return Some(pl.node);
                        }
                    }
                }
                _ => {}
            }
        }
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(node_id) = self
                .doc
                .project()
                .lanes
                .get(self.view_state.bank_lane_idx)
                .and_then(|l| l.launch.get(self.view_state.bank_launch_idx))
                .map(|entry| entry.node)
            {
                return Some(node_id);
            }
        }
        self.selected_node
    }

    pub fn evaluated_arrange_canvas(&self) -> bool {
        self.arrange_canvas_focused() && self.arrange_ui.view != ArrangeView::Placements
    }
    pub fn is_arrangement_inspection(&self) -> bool {
        matches!(
            self.overlays.top(),
            Some(crate::state::ActiveOverlay::ArrangementInspect)
        )
    }
    pub fn arrange_page_steps(&self) -> usize {
        if let Some(steps) = self.arrange_ui.page_steps {
            return steps.clamp(1, arrangement_view::MAX_VISIBLE_STEPS);
        }
        let project = self.doc.project();
        let visible_bars = self.arrange_visible_bars();
        let bar_map = project.bar_map();
        let cur_bar = bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar;
        let start_bar = cur_bar.min(project.bars.saturating_sub(visible_bars));
        let end_bar = (start_bar + visible_bars).min(project.bars.max(1));
        let span = bar_map
            .bar_start(end_bar)
            .saturating_sub(bar_map.bar_start(start_bar)) as usize;
        span.clamp(1, arrangement_view::MAX_VISIBLE_STEPS)
    }
    pub fn set_arrange_page_size(&mut self, steps: usize) {
        self.arrange_ui.page_steps = Some(steps.clamp(1, arrangement_view::MAX_VISIBLE_STEPS));
    }
    pub fn arrangement_projection(
        &self,
        start: u32,
        count: usize,
        lane: Option<Id>,
    ) -> Result<ArrangementProjection> {
        arrangement_view::arrangement_notes(
            self.doc.project(),
            self.doc.compiled(),
            self.doc.flags(),
            ArrangementRequest {
                start_step: start,
                step_count: count,
                lane,
            },
        )
    }
    /// Resolve against the current compiled revision, never a cached note payload.
    pub fn selected_arrangement_event(&self) -> Option<ArrangementNote> {
        let lane = self.selected_lane?;
        if let Some(note) = self.arrange_ui.event.and_then(|key| {
            arrangement_view::event_by_key(
                self.doc.project(),
                self.doc.compiled(),
                self.doc.flags(),
                key,
            )
            .ok()
            .flatten()
        }) {
            if note.lane == lane {
                return Some(note);
            }
        }
        arrangement_view::event_at(
            self.doc.project(),
            self.doc.compiled(),
            self.doc.flags(),
            lane,
            self.arrange_ui.step,
            None,
        )
        .ok()
        .flatten()
    }
    pub(super) fn normalize_arrangement_event(&mut self) {
        if self.arrange_ui.pitch_lane != self.selected_lane {
            self.arrange_ui.pitch_lane = self.selected_lane;
            self.arrange_ui.pitch_anchor = None;
        }
        if self.arrange_ui.event.is_some_and(|key| {
            arrangement_view::event_by_key(
                self.doc.project(),
                self.doc.compiled(),
                self.doc.flags(),
                key,
            )
            .ok()
            .flatten()
            .is_none_or(|note| Some(note.lane) != self.selected_lane)
        }) {
            self.arrange_ui.event = None;
            self.arrange_ui.source_cursor = 0;
        }
        if let Some(note) = self.selected_arrangement_event() {
            self.arrange_ui.pitch_anchor = Some(note.midi);
        }
    }
    pub(super) fn set_arrange_view(&mut self, view: ArrangeView) -> Result<Outcome> {
        let selected = self.arrange_ui.event;
        self.show_workspace(Workspace::Arrange);
        if matches!(
            self.overlays.top(),
            Some(crate::state::ActiveOverlay::Radial(_))
        ) {
            self.close_radial();
        }
        self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
        self.arrange_ui.view = view;
        self.select_at_cursor();
        self.arrange_ui.event = selected;
        self.normalize_arrangement_event();
        self.status = format!("Arrange · {} · V chooses view", view.label());
        Ok(Outcome::default())
    }
    pub(super) fn select_arrangement_event(&mut self, key: EventKey) -> Result<Outcome> {
        let note = arrangement_view::event_by_key(
            self.doc.project(),
            self.doc.compiled(),
            self.doc.flags(),
            key,
        )?
        .context("Scheduled event no longer exists")?;
        self.suspend_follow();
        self.show_workspace(Workspace::Arrange);
        if self.arrange_ui.view == ArrangeView::Placements {
            self.arrange_ui.view = ArrangeView::Overview;
        }
        self.arrange_ui.step = key.song_step;
        self.set_arrangement_event_context(&note);
        self.arrange_ui.source_cursor = 0;
        let bar_map = self.doc.project().bar_map();
        let span = bar_map.bar_at_step(u64::from(key.song_step));
        self.status = format!(
            "{} at bar {} · step {} · Enter provenance",
            cadence_core::music::note_name(note.midi),
            span.bar + 1,
            u64::from(key.song_step) - span.start_step + 1
        );
        Ok(Outcome::default())
    }
    /// An incoming gate may belong to a different placement than the cursor.
    fn set_arrangement_event_context(&mut self, note: &ArrangementNote) {
        self.arrange_ui.event = Some(note.key);
        self.arrange_ui.pitch_anchor = Some(note.midi);
        self.arrange_ui.pitch_lane = Some(note.lane);
        self.selected_lane = Some(note.lane);
        self.selected_placement = Some(note.key.placement);
        self.selected_node = Some(note.node);
        self.selected_instrument = Some(note.instrument);
        self.follow_deck();
    }
    pub(super) fn open_arrangement_inspection(&mut self) -> Result<Outcome> {
        let note = self
            .selected_arrangement_event()
            .context("No scheduled note at this song position")?;
        self.arrange_ui.event = Some(note.key);
        self.arrange_ui.source_cursor = 0;
        self.open_sheet_overlay(crate::state::ActiveOverlay::ArrangementInspect);
        Ok(self.release_held())
    }
    pub(super) fn inspect_arrangement_key(&self, key: EventKey) -> Result<ArrangementInspection> {
        let mut cached = self.arrange_ui.inspection_cache.borrow_mut();
        if let Some(entry) = cached.as_ref().filter(|entry| {
            entry.revision == self.doc.revision()
                && entry.key == key
                && entry.flags == *self.doc.flags()
        }) {
            return entry.result.clone().map_err(anyhow::Error::msg);
        }
        let result = arrangement_view::inspect_event(
            self.doc.project(),
            self.doc.compiled(),
            self.doc.flags(),
            key,
        )
        .map_err(|error| format!("{error:#}"));
        *cached = Some(CachedArrangementInspection {
            revision: self.doc.revision(),
            key,
            flags: self.doc.flags().clone(),
            result: result.clone(),
        });
        result.map_err(anyhow::Error::msg)
    }
    pub fn arrangement_inspection(&self) -> Option<EventInspectionView> {
        if !self.is_arrangement_inspection() {
            return None;
        }
        let inspection = self
            .arrange_ui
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
                    error: Some(format!("{error:#} · Esc returns to Arrange")),
                })
            }
        };
        let note = &inspection.note;
        let lane = self.lane(note.lane)?;
        let node = self.node(note.node)?;
        let instrument = self.instrument(note.instrument)?;
        // The placement that made the note, on whichever sheet it lies: the song's own, a
        // section's block or an instance's.
        let sheets = self.doc.project().sheets();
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
                                ev.velocity * 100.0,
                                ev.gate,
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
                    .doc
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
                instrument.name,
                self.channel_name(ChannelRef::Channel(note.channel)),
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
                if note.channel_muted {
                    " · Audio channel muted"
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
                .arrange_ui
                .source_cursor
                .min(sources.len().saturating_sub(1)),
            scroll_offset: self.arrange_ui.inspect_scroll_offset,
            sources,
            summary,
            error: None,
        })
    }
    pub(super) fn handle_arrangement_inspection(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Outcome::default());
        }
        if key.kind == KeyEventKind::Repeat
            && matches!(key.code, KeyCode::Enter | KeyCode::Char('s' | 'o' | 'i'))
        {
            return Ok(Outcome::default());
        }
        match key.code {
            KeyCode::Esc | KeyCode::Backspace => {
                self.close_modal();
            }
            KeyCode::Down => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                self.arrange_ui.source_cursor = self
                    .arrange_ui
                    .source_cursor
                    .saturating_add(1)
                    .min(count.saturating_sub(1));
            }
            KeyCode::Up => {
                self.arrange_ui.source_cursor = self.arrange_ui.source_cursor.saturating_sub(1)
            }
            KeyCode::Enter | KeyCode::Char('s') => return self.follow_arrangement_source(),
            KeyCode::Char('o') => return self.follow_arrangement_local(),
            KeyCode::Char('i') => return self.follow_arrangement_instrument(),
            KeyCode::Char(' ') => {
                return self.apply(Action::Play {
                    playing: !self.live.playing,
                })
            }
            _ => {}
        }
        Ok(Outcome::default())
    }
    fn inspected_arrangement_event(&self) -> Result<ArrangementNote> {
        let key = self
            .arrange_ui
            .event
            .context("Selected event is no longer present")?;
        arrangement_view::event_by_key(
            self.doc.project(),
            self.doc.compiled(),
            self.doc.flags(),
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
        self.close_modal();
        self.set_arrangement_event_context(&note);
        self.selected_node = Some(source.node);
        self.show_workspace(Workspace::Pattern);
        self.scope = EditScope::Definition;
        self.cursor = source.step;
        self.query.clear();
        self.status = format!(
            "{} · source offset {} / step {} · Esc returns to event",
            source.name,
            source.step,
            source.step + 1
        );
        Ok(Outcome::default())
    }
    fn follow_arrangement_local(&mut self) -> Result<Outcome> {
        let note = self.inspected_arrangement_event()?;
        self.push_back();
        self.suspend_follow();
        self.close_modal();
        self.set_arrangement_event_context(&note);
        self.show_workspace(Workspace::Pattern);
        self.scope = EditScope::Placement(note.key.placement);
        self.cursor = note.local_step as usize;
        self.status =
            "Placement-local occurrence · underlying node stays unchanged · Esc returns to event"
                .into();
        Ok(Outcome::default())
    }
    fn follow_arrangement_instrument(&mut self) -> Result<Outcome> {
        let note = self.inspected_arrangement_event()?;
        self.push_back();
        self.close_modal();
        self.set_arrangement_event_context(&note);
        self.show_detail(Detail::Instrument(note.instrument));
        Ok(Outcome::default())
    }

    /// Resolve a bar-aligned `(start_step, length_steps)` span for zero-modal placement creation
    /// at `step` on the arrangement timeline.
    fn resolve_quick_placement_span(&self, step: u32) -> (u32, u32) {
        let project = self.doc.project();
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
            .doc
            .project()
            .time_signature_at(u64::from(start_step))
            .steps_per_bar()
            .max(1) as u32;
        let name = crate::unique_name_in(
            &format!("{lane_name} clip"),
            self.doc.project().nodes.iter().filter_map(Node::name_str),
        );
        let ids = self.doc.fresh_ids(2)?;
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
        let mut out = self.commit(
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
            self.stash_focused();
            if self.layout.set_focus(pat_tile) {
                self.load_focused();
            }
        } else {
            self.show_workspace(Workspace::Pattern);
        }
        self.selected_lane = Some(lane_id);
        self.selected_placement = Some(placement_id);
        self.selected_node = Some(node_id);
        self.arrange_ui.step = start_step;
        self.scope = EditScope::Definition;
        self.cursor = 0;
        // Align the transport playhead to the snapped start of the newly created clip
        // instead of leaving it stranded at the first click's sub-bar step.
        if let Ok(cue_out) = self.apply(Action::CueSong {
            step: start_step as usize,
            play: self.live.playing,
        }) {
            out.transport.extend(cue_out.transport);
        }
        self.sync_kit_octave_for_node(node_id, EditScope::Definition, true);
        self.sync_view();
        self.status = format!("Created '{name}' on '{lane_name}' · Cmd/Ctrl+Z undoes");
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
        let ids = self.doc.fresh_ids(1)?;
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
        self.selected_lane = Some(lane_id);
        self.selected_placement = Some(placement_id);
        self.selected_node = Some(node_id);
        self.arrange_ui.step = start_step;
        self.sync_view();
        self.status = format!("Placed '{node_name}' on '{lane_name}' · Cmd/Ctrl+Z undoes");
        Ok(out)
    }

    /// Directly add a new Audio channel + starter Synth Rack + Arrangement Lane in one atomic
    /// undo commit (zero-modal `+ Lane` action).
    pub(crate) fn quick_add_lane(&mut self) -> Result<Outcome> {
        let project = self.doc.project();
        ensure!(
            project.lanes.len() < cadence_core::material::MAX_LANES,
            "Lane limit reached ({})",
            cadence_core::material::MAX_LANES
        );
        ensure!(
            project.instruments.len() < cadence_core::material::MAX_INSTRUMENTS,
            "Instrument limit reached ({})",
            cadence_core::material::MAX_INSTRUMENTS
        );
        let base_idx = project.lanes.len() + 1;
        let lane_name = crate::unique_name_in(
            &format!("Track {base_idx}"),
            project.lanes.iter().map(|l| l.name.as_str()),
        );
        let inst_name = crate::unique_name_in(
            &format!("{lane_name} Synth"),
            project.instruments.iter().map(|i| i.name.as_str()),
        );
        let ch_name = crate::unique_name_in(
            &lane_name,
            project.mixer.channels.iter().map(|c| c.name.as_str()),
        );
        let ids = self.doc.fresh_ids(3)?;
        let (ch_id, inst_id, lane_id) = (ids[0], ids[1], ids[2]);
        let rack =
            cadence_core::rack::RackPatch::from_template(cadence_core::rack::RackTemplate::Synth);
        let had_no_instruments = self.doc.project().instruments.is_empty();
        let out = self.commit(
            vec![
                Edit::CreateChannel {
                    channel: Channel::new(ch_id, ChannelKind::Audio, ch_name),
                },
                Edit::CreateInstrument {
                    instrument: InstrumentInstance {
                        id: inst_id,
                        name: inst_name,
                        rack,
                        channel: ch_id,
                    },
                },
                Edit::PutLane {
                    lane: Lane {
                        id: lane_id,
                        name: lane_name.clone(),
                        instrument: inst_id,
                        voice: VoiceSlots::default(),
                        launch: Vec::new(),
                        placements: Vec::new(),
                    },
                },
            ],
            format!("Added lane '{lane_name}'"),
        )?;
        self.selected_lane = Some(lane_id);
        self.selected_instrument = Some(inst_id);
        self.selected_channel = ChannelRef::Channel(ch_id);
        self.selected_placement = None;
        if had_no_instruments {
            self.layout.promote_bank_placeholder_to_rack(inst_id);
        }
        self.sync_view();
        self.status = format!("Added '{lane_name}' · Double-click lane to create a pattern");
        Ok(out)
    }

    fn find_follow_tile(&self, kind: layout::DeckKind) -> Option<layout::TileId> {
        self.layout
            .visible()
            .into_iter()
            .find(|&id| {
                self.layout.deck(id).is_some_and(|d| d.kind == kind) && !self.layout.is_pinned(id)
            })
            .or_else(|| {
                self.layout
                    .visible()
                    .into_iter()
                    .find(|&id| self.layout.deck(id).is_some_and(|d| d.kind == kind))
            })
    }
}
