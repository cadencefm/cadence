//! Modal object workflows and authoring draft submission.
//! All pending objects are materialized in one atomic validated transaction.
use super::form::{
    validate_printable_name, DraftCandidate, DraftField, DraftFieldView, DraftInput,
    DraftSubmission, DraftView,
};
use super::pattern::Draft;
use super::plan::{
    ChannelChoice, InstrumentChoice, InstrumentSpec, LaneChoice, LaneSpec, ModNodeChoice,
    NodeChoice, PlacementSpec, SoundChoice, WorkflowContext, WorkflowKind, WorkflowOutcome,
    WorkflowPlan,
};
use super::workflow::WorkflowDraft;
use crate::*;

pub(crate) const CREATE_CHOICES: &[(char, &str, &str)] = &[
    ('p', "Placed lane", "Notes + sound + lane + placement"),
    ('n', "Notes", "Literal note/chord source"),
    ('r', "Rhythm", "Trigger source"),
    ('d', "Degrees", "Held harmonic offsets"),
    ('v', "Values", "Normalized control points"),
    ('s', "Seeded values", "Deterministic normalized variation"),
    ('g', "Seeded degrees", "Deterministic scale-degree offsets"),
    ('e', "Euclidean", "Bjorklund rhythm E(pulses, steps, rot)"),
    ('a', "Derive node", "All 18 transforms + Variation"),
    ('i', "Instrument", "Synth, Sampler, Kit, or Modular Rack"),
    ('l', "Lane", "Arrangement lane owning an instrument"),
    ('o', "Placement", "Schedule a node on a lane"),
    ('t', "Section", "Named timeline section (Alt+1–0 jump)"),
    ('c', "Channel", "Audio, Group, or Return mixer bus"),
    ('f', "Effect", "Insert any of the 8 studio FX devices"),
    ('w', "Send", "Route channel send to a Return bus"),
    ('u', "Duck", "Lane-triggered sidechain duck envelope"),
    (
        'y',
        "Modulation",
        "Modulate Rack, FX, Channel, Macro, or Score",
    ),
];

#[derive(Default)]
struct CommittedSelection {
    node: Option<Id>,
    new_node: bool,
    instrument: Option<Id>,
    lane: Option<Id>,
    placement: Option<Id>,
    channel: Option<ChannelRef>,
    section_start: Option<u32>,
}

struct PlanBuilder {
    ids: std::vec::IntoIter<Id>,
    edits: Vec<Edit>,
    prepared_rack: Option<RackPatch>,
    selected: CommittedSelection,
}

impl PlanBuilder {
    fn id(&mut self) -> Id {
        self.ids.next().expect("workflow ID count matches plan")
    }

    fn node(&mut self, choice: &NodeChoice) -> Id {
        match choice {
            NodeChoice::Existing(id) => *id,
            NodeChoice::NewNotes { name, length } => {
                let id = self.id();
                self.edits.push(Edit::PutNode {
                    node: Node {
                        id,
                        name: name.clone(),
                        body: NodeBody::Notes {
                            length_steps: *length as u32,
                            events: Vec::new(),
                        },
                    },
                });
                self.selected.new_node = true;
                id
            }
        }
    }

    fn instrument(&mut self, spec: &InstrumentSpec) -> Id {
        let channel = match &spec.channel {
            ChannelChoice::Existing(id) => *id,
            ChannelChoice::New { name } => {
                let id = self.id();
                self.edits.push(Edit::CreateChannel {
                    channel: Channel::new(id, ChannelKind::Audio, name.clone()),
                });
                id
            }
        };
        let rack = self
            .prepared_rack
            .take()
            .expect("instrument rack prepared before IDs");
        let id = self.id();
        self.edits.push(Edit::CreateInstrument {
            instrument: InstrumentInstance {
                id,
                name: spec.name.clone(),
                rack,
                channel,
            },
        });
        self.selected.instrument = Some(id);
        id
    }

    fn lane(&mut self, spec: &LaneSpec) -> Id {
        let instrument = match &spec.instrument {
            InstrumentChoice::Existing(id) => *id,
            InstrumentChoice::New(spec) => self.instrument(spec),
        };
        let id = self.id();
        self.edits.push(Edit::PutLane {
            lane: Lane {
                id,
                name: spec.name.clone(),
                instrument,
                voice: spec.voice,
                launch: Vec::new(),
                placements: Vec::new(),
            },
        });
        self.selected.instrument = Some(instrument);
        self.selected.lane = Some(id);
        id
    }

    fn placement(&mut self, spec: &PlacementSpec) {
        let node = self.node(&spec.node);
        let lane = match &spec.lane {
            LaneChoice::Existing(id) => *id,
            LaneChoice::New(spec) => self.lane(spec),
        };
        let id = self.id();
        self.edits.push(Edit::PutPlacement {
            lane,
            placement: Placement {
                id,
                node,
                start_step: spec.start_step as i32,
                length_steps: spec.length_steps,
                phase: spec.phase,
                offset_steps: spec.offset_steps,
                context: ContextMode::Follow,
                voice: VoiceSlots::default(),
                exceptions: Vec::new(),
            },
        });
        self.selected.node = Some(node);
        self.selected.lane = Some(lane);
        self.selected.placement = Some(id);
    }
}

fn plan_sound_choice(plan: &WorkflowPlan) -> Option<&SoundChoice> {
    let instrument = match plan {
        WorkflowPlan::Instrument(i) => Some(i),
        WorkflowPlan::Lane(l) => match &l.instrument {
            InstrumentChoice::New(i) => Some(i),
            _ => None,
        },
        WorkflowPlan::Place(p) | WorkflowPlan::PlacedLane(p) => match &p.lane {
            LaneChoice::New(l) => match &l.instrument {
                InstrumentChoice::New(i) => Some(i),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    instrument.map(|i| &i.sound)
}

fn materialize_inline_sides(
    ids: &mut std::vec::IntoIter<Id>,
    edits: &mut Vec<Edit>,
    body: &mut NodeBody,
    inline_sides: Vec<(usize, NodeBody)>,
) -> Result<()> {
    for (side_idx, side_body) in inline_sides {
        let side_id = ids.next().context("Allocated ID count mismatch")?;
        edits.push(Edit::PutNode {
            node: Node::new(side_id, side_body),
        });
        if let NodeBody::Apply { side, .. } = body {
            ensure!(
                side_idx < side.len(),
                "Inline side-input index out of range"
            );
            side[side_idx] = side_id;
        }
    }
    Ok(())
}

impl App {
    fn automatable_mod_target(&self, addr: ParamAddress) -> Option<ParamAddress> {
        (addr.is_automatable() && self.doc.project().validate_address(addr).is_ok()).then_some(addr)
    }

    /// Commit a validated [`DraftSubmission`] from `Mode::Authoring`, atomically
    /// materializing any inline side-input nodes in the same transaction as the parent node.
    pub(crate) fn commit_authoring(&mut self, mut submission: DraftSubmission) -> Result<Outcome> {
        if let Some(site) = submission.wrap {
            if submission.inline_sides.is_empty() {
                if let NodeBody::Apply {
                    op,
                    bypassed: false,
                    side,
                    ..
                } = submission.body
                {
                    return self.apply(Action::Wrap {
                        site,
                        transform: op,
                        side,
                        name: submission.name,
                    });
                }
            }
            let (input, reader) = self.chain_site_reads(site)?;
            let validated_name =
                match submission.name {
                    Some(raw) if !raw.trim().is_empty() => {
                        let clean = validate_printable_name("Node", &raw, 120)?;
                        ensure!(
                            !self.doc.project().nodes.iter().any(|n| n
                                .name_str()
                                .is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                            "Node '{clean}' already exists"
                        );
                        Some(clean)
                    }
                    _ => None,
                };
            match &mut submission.body {
                NodeBody::Apply { main, .. } => *main = input,
                NodeBody::Variation { base, .. } => *base = input,
                _ => bail!("Wrap submission must be a transform or variation node"),
            }
            let mut ids = self
                .doc
                .fresh_ids(1 + submission.inline_sides.len())?
                .into_iter();
            let mut edits = Vec::with_capacity(2 + submission.inline_sides.len());
            materialize_inline_sides(
                &mut ids,
                &mut edits,
                &mut submission.body,
                submission.inline_sides,
            )?;
            let main_id = ids.next().context("Allocated ID count mismatch")?;
            let display = validated_name
                .clone()
                .unwrap_or_else(|| submission.body.summary());
            let label = format!("{reader} now plays {display}");
            edits.push(Edit::PutNode {
                node: Node {
                    id: main_id,
                    name: validated_name,
                    body: submission.body,
                },
            });
            edits.push(self.chain_site_edit(site, main_id)?);
            let out = self.commit(edits, label)?;
            if matches!(site, ChainSite::Placement(_) | ChainSite::Launch { .. }) {
                self.selected_node = Some(main_id);
            }
            self.sync_view();
            self.focus_chain_row(main_id);
            if self.graph_focused() && self.view_state.graph_mode == GraphMode::Composition {
                self.focus_composition_target(crate::view::CompositionTarget::Node(main_id));
            }
            return Ok(out);
        }

        if let Some(id) = submission.target {
            ensure!(self.node(id).is_some(), "The edited node no longer exists");
            if submission.inline_sides.is_empty() {
                return self.apply(Action::Edit {
                    edit: Edit::PutNode {
                        node: Node {
                            id,
                            name: submission.name,
                            body: submission.body,
                        },
                    },
                });
            }
            let mut ids = self
                .doc
                .fresh_ids(submission.inline_sides.len())?
                .into_iter();
            let mut edits = Vec::with_capacity(1 + submission.inline_sides.len());
            materialize_inline_sides(
                &mut ids,
                &mut edits,
                &mut submission.body,
                submission.inline_sides,
            )?;
            let display = submission
                .name
                .clone()
                .unwrap_or_else(|| submission.body.summary());
            edits.push(Edit::PutNode {
                node: Node {
                    id,
                    name: submission.name,
                    body: submission.body,
                },
            });
            return self.commit(edits, format!("Updated node '{display}'"));
        }

        if submission.inline_sides.is_empty() {
            return self.apply(Action::CreateNode {
                name: submission.name,
                body: submission.body,
            });
        }

        let project = self.doc.project();
        let resolved_name = match submission.name {
            Some(raw) if !raw.trim().is_empty() => {
                let clean = validate_printable_name("Node", &raw, 120)?;
                ensure!(
                    !project
                        .nodes
                        .iter()
                        .any(|n| n.name_str().is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                    "Node '{clean}' already exists"
                );
                clean
            }
            _ => {
                let default_base = match &submission.body {
                    NodeBody::Apply { op, main, .. } => crate::derivation_name(project, op, *main),
                    _ => submission.body.label().to_string(),
                };
                crate::unique_name(
                    &default_base,
                    project.nodes.iter().filter_map(|n| n.name_str()),
                    Some(120),
                )
            }
        };
        let mut ids = self
            .doc
            .fresh_ids(1 + submission.inline_sides.len())?
            .into_iter();
        let mut edits = Vec::with_capacity(1 + submission.inline_sides.len());
        materialize_inline_sides(
            &mut ids,
            &mut edits,
            &mut submission.body,
            submission.inline_sides,
        )?;
        let new_id = ids.next().context("Allocated ID count mismatch")?;
        edits.push(Edit::PutNode {
            node: Node::named(new_id, resolved_name.clone(), submission.body),
        });
        let out = self.commit(edits, format!("Created node '{resolved_name}'"))?;
        self.select_node(new_id)?;
        Ok(out)
    }

    pub(crate) fn workflow_context(&self) -> WorkflowContext {
        if self.graph_focused() {
            if let Some(target) = self.focused_graph_entity() {
                let mut ctx = WorkflowContext {
                    node: self.selected_node,
                    instrument: self.active_instrument(),
                    lane: self.selected_lane,
                    channel: None,
                    mixer_channel: None,
                    effect: None,
                    macro_slot: None,
                    mod_target: None,
                    send_target: None,
                    arrange_step: self.arrange_ui.step,
                };
                match target {
                    crate::view::GraphTarget::Node(id) => {
                        ctx.node = Some(id);
                    }
                    crate::view::GraphTarget::Lane(id) => {
                        ctx.lane = Some(id);
                        if let Some(lane) = self.lane(id) {
                            ctx.instrument = Some(lane.instrument);
                            if let Some(node_id) = lane
                                .launch
                                .first()
                                .map(|l| l.node)
                                .or_else(|| lane.placements.first().map(|p| p.node))
                            {
                                ctx.node = Some(node_id);
                            }
                            if let Some(inst) = self.instrument(lane.instrument) {
                                ctx.channel = Some(inst.channel);
                            }
                        }
                    }
                    crate::view::GraphTarget::Macro(slot) => {
                        ctx.macro_slot = Some(slot);
                        ctx.instrument = None;
                    }
                    crate::view::GraphTarget::Instrument(id) => {
                        ctx.instrument = Some(id);
                        if let Some(inst) = self.instrument(id) {
                            ctx.channel = Some(inst.channel);
                        }
                    }
                    crate::view::GraphTarget::Channel(ch) => {
                        ctx.instrument = None;
                        ctx.mixer_channel = Some(ch);
                        if let ChannelRef::Channel(id) = ch {
                            if let Some(c) = self.channel(id) {
                                if c.kind == ChannelKind::Audio {
                                    ctx.channel = Some(id);
                                } else if c.kind == ChannelKind::Return {
                                    ctx.send_target = Some(id);
                                }
                            }
                        }
                    }
                    crate::view::GraphTarget::Effect(dev_id) => {
                        ctx.effect = Some(dev_id);
                        ctx.instrument = None;
                        if let Some((owner, _)) = self.effect(dev_id) {
                            ctx.mixer_channel = Some(owner);
                            if let ChannelRef::Channel(id) = owner {
                                if self
                                    .channel(id)
                                    .is_some_and(|c| c.kind == ChannelKind::Audio)
                                {
                                    ctx.channel = Some(id);
                                }
                            }
                        }
                    }
                }
                return ctx;
            }
        }
        let mut node = self.selected_node;
        let mut lane = self.selected_lane;
        let mut mixer_channel = None;
        let mut effect = None;
        let mut mod_target = None;
        let mut send_target = None;
        let mut channel = match self.selected_channel {
            ChannelRef::Channel(id)
                if self
                    .channel(id)
                    .is_some_and(|c| c.kind == ChannelKind::Audio) =>
            {
                Some(id)
            }
            _ => None,
        };
        if self.mixer_canvas_focused() {
            mixer_channel = Some(self.selected_channel);
            match self.view_state.mixer_slot {
                MixerSlot::Fader => {
                    mod_target = self.automatable_mod_target(ParamAddress::Channel {
                        channel: self.selected_channel,
                        param: ChannelParam::Gain,
                    });
                }
                MixerSlot::Pan => {
                    mod_target = self.automatable_mod_target(ParamAddress::Channel {
                        channel: self.selected_channel,
                        param: ChannelParam::Pan,
                    });
                }
                MixerSlot::Send(idx) => {
                    if let Some((src, ret)) = self.mixer_focused_send(idx) {
                        send_target = Some(ret);
                        mod_target = self.automatable_mod_target(ParamAddress::Send {
                            channel: ChannelRef::Channel(src),
                            target: ret,
                        });
                    }
                }
                MixerSlot::Insert(idx) => {
                    effect = self.mixer_focused_insert(idx);
                }
                MixerSlot::Output | MixerSlot::Duck(_) => {}
            }
        } else if self.deck_focused() {
            match self.detail {
                Detail::Channel(ch) => {
                    mixer_channel = Some(ch);
                    if let Some(ctrl) = self.selected_control() {
                        match ctrl.target {
                            ControlTarget::Param(addr) => {
                                mod_target = self.automatable_mod_target(addr);
                                if let ParamAddress::Send { target, .. } = addr {
                                    send_target = Some(target);
                                }
                            }
                            ControlTarget::Effect(dev) => {
                                effect = Some(dev);
                            }
                            _ => {}
                        }
                    }
                }
                Detail::Effect(dev) => {
                    effect = Some(dev);
                    mixer_channel = self.effect(dev).map(|(ch, _)| ch);
                    if let Some(ctrl) = self.selected_control() {
                        if let ControlTarget::Param(addr) = ctrl.target {
                            mod_target = self.automatable_mod_target(addr);
                        }
                    }
                }
                Detail::Instrument(inst_id) => {
                    if let Some(inst) = self.instrument(inst_id) {
                        channel = Some(inst.channel);
                    }
                    if self.rack_ui.tab == RackTab::Patchbay {
                        if let (Some(cid), Some(z)) = (
                            self.rack_ui.patchbay_cable_id,
                            self.active_rack_zone(inst_id),
                        ) {
                            mod_target = self.automatable_mod_target(ParamAddress::Cable {
                                instrument: inst_id,
                                zone: z.id,
                                cable: cid,
                            });
                        }
                    } else if let Some(ctrl) = self.selected_control() {
                        if let ControlTarget::Param(addr) = ctrl.target {
                            mod_target = self.automatable_mod_target(addr);
                        }
                    }
                }
                Detail::Lane(lane_id) => {
                    lane = Some(lane_id);
                    if let Some(inst_id) = self.lane(lane_id).map(|l| l.instrument) {
                        if let Some(inst) = self.instrument(inst_id) {
                            channel = Some(inst.channel);
                        }
                    }
                    if let Some(ctrl) = self.selected_control() {
                        if let ControlTarget::Param(addr) = ctrl.target {
                            mod_target = self.automatable_mod_target(addr);
                        }
                    }
                }
                Detail::Placement(placement_id) => {
                    if let Some((owner_lane, placement)) = self.placement(placement_id) {
                        lane = Some(owner_lane.id);
                        node = Some(placement.node);
                        if let Some(inst) = self.instrument(owner_lane.instrument) {
                            channel = Some(inst.channel);
                        }
                    }
                    if let Some(ctrl) = self.selected_control() {
                        if let ControlTarget::Param(addr) = ctrl.target {
                            mod_target = self.automatable_mod_target(addr);
                        }
                    }
                }
                Detail::Section(_) => {
                    if let Some(ctrl) = self.selected_control() {
                        if let ControlTarget::Param(addr) = ctrl.target {
                            mod_target = self.automatable_mod_target(addr);
                        }
                    }
                }
                Detail::None => {}
            }
        }
        let macro_slot = self
            .macros_focused()
            .then_some(self.view_state.macro_cursor as u8);
        WorkflowContext {
            node,
            instrument: self.active_instrument(),
            lane,
            channel,
            mixer_channel,
            effect,
            macro_slot,
            mod_target,
            send_target,
            arrange_step: self.arrange_ui.step,
        }
    }

    pub(crate) fn begin_create(&mut self) -> Result<Outcome> {
        self.clear_entry_state();
        let origin = Some(self.navigation());
        self.open_sheet_overlay(ActiveOverlay::Create { cursor: 0, origin });
        Ok(self.release_held())
    }

    pub(crate) fn create_view(&self) -> DraftView {
        DraftView {
            title: "NEW · choose an object".into(),
            fields: Vec::<DraftFieldView>::new(),
            field: DraftField::Kind,
            field_label: "Create".into(),
            input: DraftInput::Choice,
            text: String::new(),
            replace_on_type: false,
            query: String::new(),
            searching: false,
            candidates: CREATE_CHOICES
                .iter()
                .map(|&(key, label, detail)| DraftCandidate {
                    id: None,
                    key: Some(key),
                    label: label.into(),
                    detail: detail.into(),
                })
                .collect(),
            selected: Some(self.overlays.create_cursor().min(CREATE_CHOICES.len() - 1)),
            scroll_offset: None,
            summary: "Choose a type; the pending form is cancellable and commits once.".into(),
            preview: Vec::new(),
            error: None,
            can_commit: false,
            hints: vec![
                ("Click / Enter", "open"),
                ("type", "choose shortcut"),
                ("↑/↓", "select"),
                ("Esc", "cancel"),
            ],
        }
    }

    pub(crate) fn handle_create(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.kind == KeyEventKind::Repeat {
            return Ok(Outcome::default());
        }
        if key.code == KeyCode::Esc {
            self.cancel_workflow_origin();
            return Ok(Outcome::default());
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Outcome::default());
        }
        let chosen = match key.code {
            KeyCode::Down => {
                if let Some(c) = self.overlays.create_cursor_mut() {
                    *c = (*c + 1).min(CREATE_CHOICES.len() - 1);
                }
                None
            }
            KeyCode::Up => {
                if let Some(c) = self.overlays.create_cursor_mut() {
                    *c = c.saturating_sub(1);
                }
                None
            }
            KeyCode::Enter => {
                Some(CREATE_CHOICES[self.overlays.create_cursor().min(CREATE_CHOICES.len() - 1)].0)
            }
            KeyCode::Char(c) => {
                let lower = c.to_ascii_lowercase();
                CREATE_CHOICES
                    .iter()
                    .find(|&&(k, _, _)| k == lower)
                    .map(|&(k, _, _)| k)
            }
            _ => None,
        };
        if let Some(choice) = chosen {
            let origin = self.overlays.take_top_origin();
            if let Some(draft) = Draft::new_node_for_key(choice, self.doc.project()) {
                self.open_sheet_overlay(ActiveOverlay::Authoring {
                    draft: Box::new(draft),
                    origin,
                });
            } else if choice == 'a' {
                self.open_sheet_overlay(ActiveOverlay::Authoring {
                    draft: Box::new(Draft::derive(self.selected_node)),
                    origin,
                });
            } else {
                let kind = match choice {
                    'i' => WorkflowKind::Instrument,
                    'l' => WorkflowKind::Lane,
                    'o' => WorkflowKind::Place,
                    't' => WorkflowKind::Section,
                    'c' => WorkflowKind::Channel,
                    'f' => WorkflowKind::Effect,
                    'w' => WorkflowKind::Send,
                    'u' => WorkflowKind::Duck,
                    'y' => WorkflowKind::Modulation,
                    _ => WorkflowKind::PlacedLane,
                };
                let draft = WorkflowDraft::new(
                    kind,
                    self.doc.project(),
                    self.workflow_context(),
                    &self.assets.presets,
                );
                self.open_workflow_draft(draft, origin);
            }
        }
        Ok(Outcome::default())
    }

    pub(crate) fn open_workflow_draft(&mut self, draft: WorkflowDraft, origin: Option<Navigation>) {
        let status = match draft.kind() {
            WorkflowKind::Bounce => {
                "Bounce · Enter bounces now · s scope · r range · t target · n name · l arrange lane · Esc cancel"
                    .into()
            }
            WorkflowKind::Record => {
                "Record Audio · Enter starts now · m mode · b bars · t target · n name · p arrange · Esc cancel"
                    .into()
            }
            kind => format!(
                "{} · Enter accept · Cmd/Ctrl+Enter commit · Esc cancel",
                kind.title()
            ),
        };
        self.open_sheet_overlay(ActiveOverlay::Workflow {
            draft: Box::new(draft),
            origin,
        });
        self.status = status;
    }

    pub(crate) fn begin_workflow(&mut self, kind: WorkflowKind) -> Result<Outcome> {
        let ctx = self.workflow_context();
        self.begin_workflow_with_context(kind, ctx)
    }

    pub(crate) fn begin_workflow_with_context(
        &mut self,
        kind: WorkflowKind,
        ctx: WorkflowContext,
    ) -> Result<Outcome> {
        self.clear_entry_state();
        let origin = Some(self.navigation());
        let draft = WorkflowDraft::new(kind, self.doc.project(), ctx, &self.assets.presets);
        self.open_workflow_draft(draft, origin);
        Ok(self.release_held())
    }

    pub(crate) fn cancel_workflow_origin(&mut self) {
        let origin = self.overlays.take_top_origin();
        if matches!(
            self.overlays.top(),
            Some(
                ActiveOverlay::Create { .. }
                    | ActiveOverlay::Authoring { .. }
                    | ActiveOverlay::Workflow { .. }
            )
        ) {
            self.overlays.pop();
        }
        self.input.count = None;
        if let Some(origin) = origin {
            self.restore_navigation(origin);
        }
        self.status = "Creation cancelled · musical state unchanged".into();
    }

    pub(crate) fn handle_workflow(&mut self, key: KeyEvent) -> Result<Outcome> {
        let (mut draft, origin) = self.overlays.take_workflow().context("Workflow missing")?;
        let prev_field = draft.active_field();
        let outcome = draft.handle_key(self.doc.project(), key);
        if draft.active_field() != prev_field {
            self.help_ui.draft_scroll_offset = None;
        }
        self.overlays
            .open_sheet(ActiveOverlay::Workflow { draft, origin });
        self.apply_workflow_outcome(outcome)
    }

    pub(crate) fn apply_workflow_outcome(&mut self, outcome: WorkflowOutcome) -> Result<Outcome> {
        match outcome {
            WorkflowOutcome::Continue => Ok(Outcome::default()),
            WorkflowOutcome::Cancel => {
                self.cancel_workflow_origin();
                Ok(self.stop_preview_audition_silent())
            }
            WorkflowOutcome::ChooseSample => self.begin_sample_browser(BrowserTarget::Workflow),
            WorkflowOutcome::BrowseFolder => {
                self.status = "Opening native folder picker…".into();
                Ok(Outcome {
                    file_dialog: Some(FileDialogRequest::PickWorkflowSampleFolder),
                    ..Outcome::default()
                })
            }
            WorkflowOutcome::AuditionPreset(preset_id) => {
                let (name, rack) = preset_id
                    .as_deref()
                    .and_then(|id| self.assets.presets.find(id))
                    .map(|e| (e.name.clone(), e.patch.clone()))
                    .unwrap_or_else(|| ("Init Synth".into(), RackPatch::default_synth()));
                let midi = self.doc.project().root_midi;
                self.toggle_rack_preview(
                    preview::PreviewAuditionTarget::WorkflowPreset { preset_id, midi },
                    rack,
                    midi,
                    0.8,
                    format!("{name} ({})", cadence_core::music::note_name(midi)),
                )
            }
            WorkflowOutcome::Submit(plan) => match self.commit_workflow(&plan) {
                Ok(outcome) => Ok(outcome),
                Err(error) => {
                    let message = format!("{error:#}");
                    if let Some(draft) = self.overlays.workflow_mut() {
                        draft.set_error(message.clone());
                    }
                    self.status = message;
                    Ok(Outcome::default())
                }
            },
        }
    }

    /// Populate `DraftField::SampleFolder` on an active `Workflow` draft from a native OS
    /// folder dialog selection.
    pub fn apply_workflow_sample_folder(&mut self, path: PathBuf) -> Result<Outcome> {
        let draft = self
            .overlays
            .workflow_mut()
            .context("No active workflow draft awaiting a sample folder")?;
        let display = path.to_string_lossy().into_owned();
        ensure!(
            draft.active_field() == DraftField::SampleFolder,
            "Active workflow field is not SampleFolder"
        );
        draft.set_sample_folder(display.clone());
        self.status = format!("Selected sample folder: {display} · press Enter to import");
        Ok(Outcome::default())
    }

    fn finish_workflow_action(&mut self, mut outcome: Outcome) -> Result<Outcome> {
        if self.is_any_auditioning() {
            let restored = self.stop_audition()?;
            outcome.merge(restored);
        }
        outcome.merge(self.stop_preview_audition_silent());
        if matches!(
            self.overlays.top(),
            Some(ActiveOverlay::Workflow { .. } | ActiveOverlay::Authoring { .. })
        ) {
            self.overlays.pop();
        }
        Ok(outcome)
    }

    fn commit_workflow(&mut self, plan: &WorkflowPlan) -> Result<Outcome> {
        plan.validate(self.doc.project())?;
        // Delegate single-action workflows directly to their authoritative SPOT actions.
        match plan {
            WorkflowPlan::RenameInstrument { instrument, name } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::RenameInstrument {
                    instrument: *instrument,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::RenameLane { lane, name } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::RenameLane {
                    lane: *lane,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::EditLaunchable { lane, entry } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::AddLaunchable {
                    lane: *lane,
                    entry: *entry,
                })?;
                let node_name = self
                    .node(entry.node)
                    .map_or_else(|| format!("Node #{}", entry.node), Node::display_name);
                let lane_name = self
                    .lane(*lane)
                    .map_or("Lane", |l| l.name.as_str())
                    .to_string();
                self.status = format!(
                    "Updated '{node_name}' on '{lane_name}' ({:?}, {:+} steps)",
                    entry.phase, entry.offset_steps
                );
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::FreezeNode {
                node,
                name,
                start,
                length,
            } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::FreezeNode {
                    source: *node,
                    name: Some(name.clone()),
                    start: *start,
                    length: *length,
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::RenameChannel { channel, name } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::RenameChannel {
                    channel: *channel,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::RenameEffect { device, name } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::RenameEffect {
                    device: *device,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::RenameMacro { index, name } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::RenameMacro {
                    index: *index,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Effect { channel, kind } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::AddEffect {
                    channel: *channel,
                    kind: kind.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::MoveEffect {
                device,
                channel,
                position,
            } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::MoveEffect {
                    device: *device,
                    channel: *channel,
                    position: *position,
                })?;
                self.selected_channel = *channel;
                if matches!(self.detail, Detail::Effect(id) if id == *device) {
                    self.show_detail(Detail::Effect(*device));
                }
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Send {
                source,
                target: ChannelChoice::Existing(ret_id),
                amount,
            } if *amount <= 0.0001 => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::SetChannelSend {
                    channel: *source,
                    target: *ret_id,
                    amount: None,
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::ZoneImportFolder { instrument, folder } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply_zone_import_folder(Some(*instrument), folder.clone())?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::SavePreset {
                instrument,
                name,
                category,
            } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let slug = crate::bounce::slugify_bounce(name);
                let path = self
                    .doc
                    .asset_base()
                    .join("presets")
                    .join(format!("{slug}.preset.json"));
                self.save_instrument_preset_to_path(
                    *instrument,
                    name,
                    Some(category.clone()),
                    &path,
                )?;
                return self.finish_workflow_action(Outcome::default());
            }
            WorkflowPlan::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::Bounce {
                    scope: Some(*scope),
                    name: name.clone(),
                    create_lane: *create_lane,
                    target: Some(target.clone()),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Record {
                mode,
                bars,
                name,
                place_in_arrange,
                target,
            } => {
                if let Some(origin) = self.overlays.take_top_origin() {
                    self.restore_navigation(origin);
                }
                let out = self.apply(Action::StartAudioRecord {
                    mode: Some(*mode),
                    target: Some(target.clone()),
                    place_in_arrange: Some(*place_in_arrange),
                    bars: *bars,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            _ => {}
        }

        // Prepare and verify exact sample / folder references before allocating authored IDs.
        let prepared_rack = plan_sound_choice(plan)
            .map(|sound| self.materialize_sound_choice(sound, true))
            .transpose()?;
        let count = plan.new_object_count();
        let mut builder = PlanBuilder {
            ids: self.doc.fresh_ids(count)?.into_iter(),
            edits: Vec::new(),
            prepared_rack,
            selected: CommittedSelection::default(),
        };
        let label: String = match plan {
            WorkflowPlan::Instrument(i) => {
                builder.instrument(i);
                "Created workflow objects in one transaction".into()
            }
            WorkflowPlan::Lane(l) => {
                builder.lane(l);
                format!("Created lane '{}'", l.name)
            }
            WorkflowPlan::AddLaunchable {
                lane,
                node,
                phase,
                offset_steps,
            } => {
                let node_id = builder.node(node);
                builder.selected.node = Some(node_id);
                builder.selected.lane = Some(*lane);
                builder.edits.push(Edit::AddLaunchable {
                    lane: *lane,
                    entry: Launchable {
                        node: node_id,
                        phase: *phase,
                        offset_steps: *offset_steps,
                    },
                });
                let lane_name = self.lane(*lane).map_or("Lane", |l| l.name.as_str());
                format!("Added launch slot to '{lane_name}'")
            }
            WorkflowPlan::Place(p) | WorkflowPlan::PlacedLane(p) => {
                builder.placement(p);
                "Created workflow objects in one transaction".into()
            }
            WorkflowPlan::Section {
                id,
                instance,
                name,
                start_step,
                length_steps,
                conductor,
            } => {
                let sec_id = id.unwrap_or_else(|| builder.id());
                // Editing a section keeps its section values and items while updating name,
                // length, and ConductorSlots (key, harmony, tempo, feel).
                let carried = id.and_then(|edited| {
                    self.doc
                        .project()
                        .sections
                        .iter()
                        .find(|section| section.id == edited)
                        .cloned()
                });
                builder.edits.push(Edit::PutSection {
                    section: Section {
                        id: sec_id,
                        name: name.clone(),
                        length_steps: *length_steps,
                        conductor: conductor.clone(),
                        ..carried.unwrap_or_else(|| Section::new(sec_id, "", *length_steps))
                    },
                });
                // An instance that is moved keeps what it plays of its own.
                let moved = instance.and_then(|moved| {
                    self.doc
                        .project()
                        .instances
                        .iter()
                        .find(|existing| existing.id == moved)
                        .cloned()
                });
                let placed = match moved {
                    Some(existing) => SectionInstance {
                        start_step: *start_step,
                        ..existing
                    },
                    None => SectionInstance::new(builder.id(), sec_id, *start_step),
                };
                builder.edits.push(Edit::PutInstance { instance: placed });
                builder.selected.section_start = Some(*start_step);
                if id.is_some() {
                    format!("Updated section {name}")
                } else {
                    format!("Created section {name}")
                }
            }
            WorkflowPlan::Channel { name, kind, output } => {
                let id = builder.id();
                let mut ch = Channel::new(id, *kind, name.clone());
                ch.output = *output;
                builder.edits.push(Edit::CreateChannel { channel: ch });
                builder.selected.channel = Some(ChannelRef::Channel(id));
                format!("Created {} channel {name}", kind.label())
            }
            WorkflowPlan::Send {
                source,
                target,
                amount,
            } => {
                let ret_id = match target {
                    ChannelChoice::Existing(id) => *id,
                    ChannelChoice::New { name } => {
                        let id = builder.id();
                        builder.edits.push(Edit::CreateChannel {
                            channel: Channel::new(id, ChannelKind::Return, name.clone()),
                        });
                        id
                    }
                };
                let mut sends = self
                    .channel(*source)
                    .context("Source channel missing")?
                    .sends
                    .clone();
                if let Some(existing) = sends.iter_mut().find(|s| s.target == ret_id) {
                    existing.amount = *amount;
                } else {
                    sends.push(ChannelSend {
                        target: ret_id,
                        amount: *amount,
                    });
                }
                builder.edits.push(Edit::UpdateChannelMeta {
                    id: *source,
                    name: None,
                    output: None,
                    sends: Some(sends),
                });
                builder.selected.channel = Some(ChannelRef::Channel(*source));
                "Updated channel send".into()
            }
            WorkflowPlan::Duck {
                id,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => {
                let duck_id = id.unwrap_or_else(|| builder.id());
                builder.edits.push(Edit::PutDuck {
                    duck: Duck {
                        id: duck_id,
                        name: name.clone(),
                        source_lane: *source_lane,
                        target: *target,
                        depth: *depth,
                        recovery_ms: *recovery_ms,
                    },
                });
                builder.selected.channel = Some(*target);
                if id.is_some() {
                    format!("Updated duck {name}")
                } else {
                    format!("Created duck {name}")
                }
            }
            WorkflowPlan::Modulation {
                id,
                name,
                node,
                target,
            } => {
                if let ParamAddress::Macro { index } = *target {
                    if self.doc.project().macro_control(index).is_none() {
                        builder.edits.push(Edit::PutMacro {
                            macro_control: cadence_core::macros::MacroControl::new(
                                index,
                                cadence_core::macros::MacroControl::default_name(index),
                            ),
                        });
                    }
                }
                let node_id = match node {
                    ModNodeChoice::Existing(nid) => *nid,
                    ModNodeChoice::NewValues { name: node_name } => {
                        let nid = builder.id();
                        builder.edits.push(Edit::PutNode {
                            node: Node {
                                id: nid,
                                name: node_name.clone(),
                                body: NodeBody::Values {
                                    unit: ValueUnit::Normalized,
                                    period: 16,
                                    mode: ValueMode::Ramp,
                                    points: vec![ValuePoint {
                                        step: 0,
                                        value: 0.5,
                                    }],
                                },
                            },
                        });
                        nid
                    }
                };
                let mod_id = id.unwrap_or_else(|| builder.id());
                builder.edits.push(Edit::PutModulation {
                    modulation: Modulation {
                        id: mod_id,
                        name: name.clone(),
                        node: node_id,
                        target: *target,
                    },
                });
                if id.is_some() {
                    format!("Updated modulation {name}")
                } else {
                    format!("Created modulation {name}")
                }
            }
            WorkflowPlan::RenameInstrument { .. }
            | WorkflowPlan::RenameLane { .. }
            | WorkflowPlan::EditLaunchable { .. }
            | WorkflowPlan::FreezeNode { .. }
            | WorkflowPlan::RenameChannel { .. }
            | WorkflowPlan::RenameEffect { .. }
            | WorkflowPlan::RenameMacro { .. }
            | WorkflowPlan::Effect { .. }
            | WorkflowPlan::MoveEffect { .. }
            | WorkflowPlan::ZoneImportFolder { .. }
            | WorkflowPlan::SavePreset { .. }
            | WorkflowPlan::Bounce { .. }
            | WorkflowPlan::Record { .. } => unreachable!("handled above"),
        };
        let selected = builder.selected;
        let mut outcome = self.commit(builder.edits, label)?;
        if self.is_any_auditioning() {
            let restored = self.stop_audition()?;
            outcome.merge(restored);
        }
        outcome.merge(self.stop_preview_audition_silent());
        let origin = self.overlays.take_top_origin();
        if matches!(
            self.overlays.top(),
            Some(ActiveOverlay::Workflow { .. } | ActiveOverlay::Authoring { .. })
        ) {
            self.overlays.pop();
        }
        if let Some(origin) = origin {
            self.restore_navigation(origin);
        }
        let stay_in_graph = self.graph_focused()
            && matches!(
                plan,
                WorkflowPlan::Send { .. }
                    | WorkflowPlan::Duck { .. }
                    | WorkflowPlan::Modulation { .. }
            );
        if stay_in_graph {
            return Ok(outcome);
        }
        if let WorkflowPlan::AddLaunchable { lane, .. } = plan {
            if let Some(node_id) = selected.node {
                if let Some(lane_idx) = self.doc.project().lanes.iter().position(|l| l.id == *lane)
                {
                    self.view_state.bank_lane_idx = lane_idx;
                    if let Some(slot_idx) = self.doc.project().lanes[lane_idx]
                        .launch
                        .iter()
                        .position(|e| e.node == node_id)
                    {
                        self.view_state.bank_launch_idx = slot_idx;
                    }
                }
                self.sync_bank_part_selection();
            }
            return Ok(outcome);
        }
        if let Some(id) = selected.placement {
            self.show_workspace(Workspace::Arrange);
            self.select_placement(id)?;
            if selected.new_node && matches!(plan, WorkflowPlan::PlacedLane(_)) {
                if let Some(node) = selected.node {
                    self.select_node(node)?;
                    self.status =
                        "Lane created · Click/drag notes or press C for Phrase Bloom".into();
                }
            }
        } else if let Some(id) = selected.lane {
            self.open_lane(id)?;
        } else if let Some(id) = selected.instrument {
            self.open_instrument(id)?;
        } else if let Some(ch) = selected.channel {
            self.open_channel(ch)?;
        } else if let Some(start_step) = selected.section_start {
            self.arrange_ui.step = start_step;
            self.show_workspace(Workspace::Arrange);
            self.select_at_cursor();
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::CREATE_CHOICES;
    use crate::{App, WorkflowKind};
    use cadence_core::material::Project;
    use std::collections::HashSet;

    #[test]
    fn create_menu_shortcuts_are_unique_lowercase_and_never_collide_with_navigation() {
        const RESERVED: [char; 3] = ['j', 'k', '/'];
        let mut seen = HashSet::new();
        for &(key, label, detail) in CREATE_CHOICES {
            let lower = key.to_ascii_lowercase();
            assert_eq!(key, lower, "Create menu '{label}' key must be lowercase");
            assert!(
                !RESERVED.contains(&lower),
                "Create menu '{label}' key '{key}' collides with {RESERVED:?}"
            );
            assert!(
                seen.insert(lower),
                "Create menu has duplicate shortcut '{key}' on '{label}'"
            );
            assert!(
                !label.is_empty() && !detail.is_empty(),
                "Create menu entry '{key}' must have a non-empty label and description"
            );
        }
        let section_desc = CREATE_CHOICES
            .iter()
            .find(|&&(k, _, _)| k == 't')
            .map(|&(_, _, d)| d)
            .expect("Section entry");
        assert!(
            section_desc.contains("Alt+1–0"),
            "Section create-menu hint must advertise Alt+1–0, got: {section_desc}"
        );
    }

    #[test]
    fn bounce_and_record_dialogs_open_through_workflow_draft_spot() {
        let mut app = App::new_in_memory(Project::demo(), "wf-spot.json".into()).unwrap();

        app.open_bounce_dialog().unwrap();
        assert_eq!(app.mode_name(), "WORKFLOW");
        assert_eq!(
            app.overlays.workflow().map(|w| w.kind()),
            Some(WorkflowKind::Bounce)
        );
        assert!(app.status.contains("Bounce · Enter bounces now"));
        assert!(app.status.contains("l arrange lane"));

        app.open_record_dialog().unwrap();
        assert_eq!(app.mode_name(), "WORKFLOW");
        assert_eq!(
            app.overlays.workflow().map(|w| w.kind()),
            Some(WorkflowKind::Record)
        );
        assert!(app.status.contains("Record Audio · Enter starts now"));
    }

    #[test]
    fn commit_authoring_wraps_control_with_inline_side_curve_and_variation_atomically() {
        use crate::drafts::{Draft, DraftOutcome};
        use crate::{Action, ChainSite, KeyCode, KeyEvent, KeyModifiers, NodeBody, TransformOp};

        let mut app = App::new_in_memory(Project::demo(), "author-commit.json".into()).unwrap();
        let placement_id = app.doc.project().lanes[0].placements[0].id;
        let orig_node = app.doc.project().lanes[0].placements[0].node;
        let site = ChainSite::Placement(placement_id);

        // 1. Wrap Placement with Control + newly allocated inline Values curve in one transaction.
        let mut draft = Draft::wrap_control(
            app.doc.project(),
            site,
            orig_node,
            "Placement".into(),
            Some("cutoff".into()),
        );
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        // Move to "+ New inline control curve" (last reference candidate) and submit.
        let count = draft.view(app.doc.project()).candidates.len();
        for _ in 0..count {
            draft.handle_key(app.doc.project(), key(KeyCode::Down));
        }
        let DraftOutcome::Submit(sub) = draft.handle_key(
            app.doc.project(),
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        ) else {
            panic!("Control wrap submission failed: {:?}", draft.input.error);
        };
        assert_eq!(sub.name, None);
        assert_eq!(sub.inline_sides.len(), 1);

        let before_nodes = app.doc.project().nodes.len();
        app.commit_authoring(sub).unwrap();
        // Both unnamed Control stage AND unnamed side Values curve survive GC at 1 pointer each.
        assert_eq!(app.doc.project().nodes.len(), before_nodes + 2);
        let new_head = app.doc.project().lanes[0].placements[0].node;
        assert_ne!(new_head, orig_node);
        let head_node = app.node(new_head).expect("new Control node exists");
        assert!(head_node.name.is_none());
        let NodeBody::Apply {
            op: TransformOp::Control { ref target },
            main,
            ref side,
            ..
        } = head_node.body
        else {
            panic!("expected Apply(Control), got {:?}", head_node.body);
        };
        assert_eq!(target, "cutoff");
        assert_eq!(main, orig_node);
        assert_eq!(side.len(), 1);
        let side_node = app.node(side[0]).expect("inline side curve survived GC");
        assert!(side_node.name.is_none());
        assert!(matches!(side_node.body, NodeBody::Values { .. }));

        // Single Undo removes both unnamed nodes and restores the original placement head.
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.doc.project().lanes[0].placements[0].node, orig_node);
        assert_eq!(app.doc.project().nodes.len(), before_nodes);

        // 2. Wrap Placement with an unnamed inline Variation node.
        let mut var_draft = Draft::wrap(app.doc.project(), site, orig_node, "Placement".into());
        var_draft.handle_key(app.doc.project(), key(KeyCode::Char('a')));
        let DraftOutcome::Submit(var_sub) = var_draft.handle_key(
            app.doc.project(),
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        ) else {
            panic!(
                "Variation wrap submission failed: {:?}",
                var_draft.input.error
            );
        };
        assert_eq!(var_sub.name, None);
        app.commit_authoring(var_sub).unwrap();
        let var_head = app.doc.project().lanes[0].placements[0].node;
        let var_node = app.node(var_head).expect("Variation node survived GC");
        assert!(var_node.name.is_none());
        assert!(matches!(
            var_node.body,
            NodeBody::Variation { base, ref changes } if base == orig_node && changes.is_empty()
        ));
    }

    #[test]
    fn commit_workflows_create_placed_lane_conductor_section_duck_and_score_modulation() {
        use crate::{KeyCode, KeyEvent, KeyModifiers, ParamAddress, VoiceSlotParam};

        let mut project = Project::demo();
        let next_free_step = project
            .instances
            .iter()
            .filter_map(|i| {
                project
                    .section(i.section)
                    .map(|s| i.start_step + s.length_steps)
            })
            .max()
            .unwrap_or(0);
        project.bars =
            (project.bar_map().bars_covering(u64::from(next_free_step)) + 8).max(project.bars);
        let mut app = App::new_in_memory(project, "wf-commit.json".into()).unwrap();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let ctrl_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL);

        // 1. PlacedLane creates an unnamed inline Notes node + lane + placement and stays in modeless STUDIO.
        let lanes_before = app.doc.project().lanes.len();
        app.begin_workflow(WorkflowKind::PlacedLane).unwrap();
        app.handle_workflow(ctrl_enter).unwrap();
        assert_eq!(app.doc.project().lanes.len(), lanes_before + 1);
        assert_eq!(app.mode_name(), "STUDIO");
        let new_lane = app.doc.project().lanes.last().unwrap();
        assert_eq!(new_lane.placements.len(), 1);
        let inline_notes = app
            .node(new_lane.placements[0].node)
            .expect("inline Notes node survives GC");
        assert!(inline_notes.name.is_none());

        // 2. Section + EditSection commit and preserve all 4 ConductorSlots (key, harmony, tempo, feel).
        app.arrange_ui.step = next_free_step;
        let sections_before = app.doc.project().sections.len();
        app.begin_workflow(WorkflowKind::Section).unwrap();
        // Step through Name -> Start -> Duration -> SectionKey -> SectionHarmony -> SectionTempo -> SectionFeel.
        for _ in 0..3 {
            app.handle_workflow(key(KeyCode::Enter)).unwrap();
        }
        for c in "F major".chars() {
            app.handle_workflow(key(KeyCode::Char(c))).unwrap();
        }
        app.handle_workflow(key(KeyCode::Enter)).unwrap(); // accept Key -> Harmony
        app.handle_workflow(key(KeyCode::Enter)).unwrap(); // accept Harmony -> Tempo
        for c in "132".chars() {
            app.handle_workflow(key(KeyCode::Char(c))).unwrap();
        }
        app.handle_workflow(key(KeyCode::Enter)).unwrap(); // accept Tempo -> Feel
        for c in "15%".chars() {
            app.handle_workflow(key(KeyCode::Char(c))).unwrap();
        }
        app.handle_workflow(ctrl_enter).unwrap();
        assert_eq!(
            app.doc.project().sections.len(),
            sections_before + 1,
            "Section commit failed: {}",
            app.status
        );
        let sec = app.doc.project().sections.last().unwrap().clone();
        assert_eq!(sec.conductor.key.as_ref().map(|k| k.root_midi), Some(65));
        assert_eq!(sec.conductor.tempo, Some(132.0));
        assert!(sec.conductor.feel.is_some_and(|f| (f - 0.15).abs() < 1e-4));

        // Round-trip through EditSection without modifying conductor fields.
        app.begin_workflow(WorkflowKind::EditSection(sec.id))
            .unwrap();
        app.handle_workflow(ctrl_enter).unwrap();
        let edited = app.doc.project().section(sec.id).unwrap();
        assert_eq!(edited.conductor, sec.conductor);

        // 3. Duck commits cleanly with `source_lane`.
        let ducks_before = app.doc.project().ducks.len();
        app.begin_workflow(WorkflowKind::Duck).unwrap();
        app.handle_workflow(ctrl_enter).unwrap();
        assert_eq!(app.doc.project().ducks.len(), ducks_before + 1);
        let duck = app.doc.project().ducks.last().unwrap();
        assert!(app.lane(duck.source_lane).is_some());

        // 4. Modulation commits a Score `ParamAddress::Lane` target atomically.
        let mods_before = app.doc.project().modulations.len();
        let lane_target = ParamAddress::Lane {
            lane: app.doc.project().lanes[0].id,
            slot: VoiceSlotParam::Dynamics,
        };
        let mut ctx = app.workflow_context();
        ctx.mod_target = Some(lane_target);
        app.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            .unwrap();
        app.handle_workflow(ctrl_enter).unwrap();
        assert_eq!(app.doc.project().modulations.len(), mods_before + 1);
        assert_eq!(
            app.doc.project().modulations.last().unwrap().target,
            lane_target
        );
    }
}
