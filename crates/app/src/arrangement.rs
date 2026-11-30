//! Song-time event inspection and navigation; no authored material is created.
use super::*;
use cadence_core::arrangement_view::{
    self, ArrangementInspection, ArrangementNote, ArrangementProjection, ArrangementRequest,
};

pub(super) struct CachedArrangementInspection {
    revision: u64,
    key: EventKey,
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
    pub sources: Vec<EventSourceView>,
    pub selected: usize,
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

    /// Capture what the song plays under the covering section at the Arrange cursor.
    pub(crate) fn capture_section_at_cursor(&mut self) -> Result<Outcome> {
        let Some(sec) = self.section_at_cursor() else {
            self.status =
                "No section covers the cursor · press nt to define a section first".into();
            return Ok(Outcome::default());
        };
        self.apply(Action::CaptureSection {
            section: sec.section,
            at_step: None,
        })
    }

    /// Detach the section instance at the Arrange cursor (or owning the highlighted block)
    /// back into ordinary Song placements.
    pub(crate) fn detach_section_at_cursor(&mut self) -> Result<Outcome> {
        let target = self
            .section_at_cursor()
            .map(|sec| (sec.section, Some(self.arrange_ui.step)))
            .or_else(|| {
                self.selected_placement
                    .and_then(|id| self.block(id))
                    .and_then(|block| self.placed_section_of(block.home))
                    .map(|sec| (sec.section, Some(sec.start_step)))
            });
        let Some((section, at_step)) = target else {
            self.status = "No section covers the cursor to detach".into();
            return Ok(Outcome::default());
        };
        self.apply(Action::DetachSection { section, at_step })
    }

    /// Open the transform wrap form for the highlighted Arrange placement directly.
    pub(crate) fn wrap_focused_placement(&mut self) -> Result<Outcome> {
        let Some(id) = self.selected_placement else {
            self.status = "No placement under cursor to wrap".into();
            return Ok(Outcome::default());
        };
        let Some(block) = self.block(id) else {
            self.status = "No placement under cursor to wrap".into();
            return Ok(Outcome::default());
        };
        if block.as_play().is_none() {
            self.status = "Cannot wrap a silence block with a transform".into();
            return Ok(Outcome::default());
        }
        self.begin_wrap(ChainSite::Placement(id))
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
        if self.bank_focused() && self.view_state.bank_mode == BankMode::Launch {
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
        if self.bank_focused() && self.view_state.bank_mode == BankMode::Launch {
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
        self.input.mode == Mode::ArrangementInspect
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
        self.input.mode = Mode::Normal;
        self.arrange_ui.view = view;
        self.select_at_cursor();
        self.arrange_ui.event = selected;
        self.normalize_arrangement_event();
        self.status = format!("Arrange · {} · v chooses view", view.label());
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
    pub(super) fn move_arrangement_event(
        &mut self,
        forward: bool,
        count: usize,
    ) -> Result<Outcome> {
        let lane = self.selected_lane.context("Create a lane first")?;
        self.suspend_follow();
        let mut moved = false;
        for _ in 0..count {
            let selected = self.selected_arrangement_event();
            let at_cursor = selected
                .as_ref()
                .filter(|note| note.key.song_step == self.arrange_ui.step);
            let cursor = arrangement_view::EventCursor {
                lane,
                song_step: self.arrange_ui.step,
                sub_step: at_cursor.map(|note| note.key.sub_step),
                tone: at_cursor.map(|note| note.key.tone),
            };
            let Some(note) = arrangement_view::adjacent_event(
                self.doc.project(),
                self.doc.compiled(),
                self.doc.flags(),
                cursor,
                forward,
            )?
            else {
                break;
            };
            self.arrange_ui.step = note.key.song_step;
            self.set_arrangement_event_context(&note);
            self.arrange_ui.source_cursor = 0;
            moved = true;
        }
        if !moved {
            self.status = if forward {
                "No later note event in this lane"
            } else {
                "No earlier note event in this lane"
            }
            .into();
        }
        Ok(Outcome::default())
    }
    pub(super) fn move_arrangement_page(&mut self, forward: bool, count: usize) -> Result<Outcome> {
        self.suspend_follow();
        let stride = self
            .arrange_page_steps()
            .saturating_mul(count)
            .min(u32::MAX as usize) as u32;
        self.arrange_ui.step = if forward {
            self.arrange_ui
                .step
                .saturating_add(stride)
                .min(self.doc.project().arrangement_steps().saturating_sub(1) as u32)
        } else {
            self.arrange_ui.step.saturating_sub(stride)
        };
        self.select_at_cursor();
        self.normalize_arrangement_event();
        Ok(Outcome::default())
    }
    pub(super) fn handle_arrange_views(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.kind == KeyEventKind::Repeat {
            return Ok(Outcome::default());
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Outcome::default());
        }
        self.input.mode = Mode::Normal;
        match crate::keymap::resolve_arrange_views_prefix(key.code, self.arrange_ui.view) {
            Some(view) => self.apply(Action::SetArrangeView { view }),
            None => Ok(Outcome::default()),
        }
    }
    pub(super) fn open_arrangement_inspection(&mut self) -> Result<Outcome> {
        let note = self
            .selected_arrangement_event()
            .context("No scheduled note at this song position · w/b finds note events")?;
        self.arrange_ui.event = Some(note.key);
        self.arrange_ui.source_cursor = 0;
        self.input.mode = Mode::ArrangementInspect;
        Ok(self.release_held())
    }
    pub(super) fn inspect_arrangement_key(&self, key: EventKey) -> Result<ArrangementInspection> {
        let mut cached = self.arrange_ui.inspection_cache.borrow_mut();
        if let Some(entry) = cached
            .as_ref()
            .filter(|entry| entry.revision == self.doc.revision() && entry.key == key)
        {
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
                    sources: Vec::new(),
                    selected: 0,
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
        Some(EventInspectionView {
            event: Some(inspection.note),
            selected: self
                .arrange_ui
                .source_cursor
                .min(sources.len().saturating_sub(1)),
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
            KeyCode::Esc | KeyCode::Backspace => self.input.mode = Mode::Normal,
            KeyCode::Char('j') | KeyCode::Down => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                self.arrange_ui.source_cursor = self
                    .arrange_ui
                    .source_cursor
                    .saturating_add(1)
                    .min(count.saturating_sub(1));
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.arrange_ui.source_cursor = self.arrange_ui.source_cursor.saturating_sub(1)
            }
            KeyCode::Enter | KeyCode::Char('s') => return self.follow_arrangement_source(),
            KeyCode::Char('o') => return self.follow_arrangement_local(),
            KeyCode::Char('i') => return self.follow_arrangement_instrument(),
            KeyCode::Char(' ') => {
                return self.apply(Action::Play {
                    playing: !self.transport.playing,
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
        self.input.mode = Mode::Normal;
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
        self.input.mode = Mode::Normal;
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
        self.input.mode = Mode::Normal;
        self.set_arrangement_event_context(&note);
        self.show_detail(Detail::Instrument(note.instrument));
        Ok(Outcome::default())
    }
}
