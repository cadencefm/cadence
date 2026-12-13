//! Route the active authoring sheet's decisions and restore its opening context.
use super::*;
use crate::controller::dispatch::authoring::Submission;
use crate::drafts::{Creation, SheetAction, WorkflowContext, WorkflowOutcome};

impl crate::Editor {
    pub(crate) fn workflow_context(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> WorkflowContext {
        let project = playback.document().project();
        let params = Parameters::for_edit(playback, assets, self.workspace().arrange().step);
        let controls = Controls::new(self.workspace(), params, playback.document().flags());
        let graph = self
            .graph_focused()
            .then(|| self.workspace().focused_graph_entity(project))
            .flatten();
        let rack = match self.workspace().focused_deck_kind() {
            Some(
                DeckKind::Rack
                | DeckKind::Effect
                | DeckKind::Sample
                | DeckKind::Pattern
                | DeckKind::Graph,
            ) => self.workspace().track_rack(project, || graph),
            _ => Some(self.workspace().selection().rack()),
        };
        let mut ctx = WorkflowContext {
            node: self.workspace().selection().node(),
            rack,
            lane: self.workspace().selection().lane(),
            effect: None,
            macro_slot: self
                .macros_focused()
                .then_some(self.workspace().macros().slot()),
            mod_target: None,
            send_target: None,
            arrange_step: self.workspace().arrange().step,
        };
        if let Some(target) = graph {
            use crate::view::GraphTarget;
            match target {
                GraphTarget::Node(id) => ctx.node = Some(id),
                GraphTarget::Lane(id) => {
                    ctx.lane = Some(id);
                    if let Some(lane) = project.lane(id) {
                        ctx.node = lane
                            .launch
                            .first()
                            .map(|l| l.node)
                            .or_else(|| project.lane_nodes(lane).next())
                            .or(ctx.node);
                    }
                }
                GraphTarget::Macro(slot) => ctx.macro_slot = Some(slot),
                GraphTarget::Rack(RackRef::Rack(id)) => {
                    ctx.send_target = project
                        .rack(id)
                        .filter(|rack| rack.role() == RackRole::Return)
                        .map(|rack| rack.id);
                }
                GraphTarget::Rack(RackRef::Master) => {}
                GraphTarget::Effect(device) => ctx.effect = Some(device),
            }
        }
        if self.workspace().mixer_canvas_focused() || self.deck_focused() {
            ctx.mod_target = controls
                .focused_automatable_control_param()
                .filter(|&address| project.validate_address(address).is_ok());
            if let Some(ParamRef::Send { target, .. }) = ctx.mod_target {
                ctx.send_target = Some(target);
            }
            if self.workspace().mixer_canvas_focused() {
                if let MixerSlot::Insert(idx) = self.workspace().mixer().slot() {
                    ctx.effect = self.workspace().mixer_focused_insert(project, idx);
                }
            } else if let Detail::Effect(device) = self.workspace().detail() {
                ctx.effect = Some(device);
            } else if ctx.mod_target.is_none() {
                if let Some(ControlTarget::Effect(device)) = controls.selected().map(|c| c.target) {
                    ctx.effect = Some(device);
                }
            }
        }
        ctx
    }

    fn origin(&self) -> Navigation {
        self.workspace().navigation(matches!(
            self.overlays().top(),
            Some(ActiveOverlay::ArrangementInspect)
        ))
    }

    pub(in crate::controller) fn begin_create(&self) -> Reply {
        Reply::PresentSheet(Box::new(PropertySheet::create(Some(self.origin()))))
    }

    pub(in crate::controller) fn begin_authoring(&self, draft: Draft) -> Result<Reply> {
        Ok(Reply::PresentSheet(Box::new(PropertySheet::material(
            draft,
            Some(self.origin()),
        ))))
    }

    pub(in crate::controller) fn begin_workflow(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        kind: WorkflowKind,
    ) -> Result<Reply> {
        let context = self.workflow_context(playback, assets);
        self.begin_workflow_with_context(playback, assets, kind, context)
    }

    fn draft_for(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        kind: WorkflowKind,
        context: WorkflowContext,
    ) -> Result<WorkflowDraft> {
        let project = playback.document().project();
        let presets = assets.presets();
        let target = || {
            self.workspace()
                .default_bounce_target(project)
                .unwrap_or_default()
        };
        Ok(match kind {
            WorkflowKind::Bounce => WorkflowDraft::bounce(
                project,
                context,
                self.workspace().default_bounce_scope(playback)?,
                target(),
                presets,
            ),
            WorkflowKind::Record => WorkflowDraft::record(
                project,
                context,
                RecordingMode::default(),
                playback.loop_bars().map(|(a, b)| b - a + 1),
                target(),
                presets,
            ),
            _ => WorkflowDraft::new(kind, project, context, presets),
        })
    }

    pub(in crate::controller) fn begin_workflow_with_context(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        kind: WorkflowKind,
        context: WorkflowContext,
    ) -> Result<Reply> {
        let draft = self.draft_for(playback, assets, kind, context)?;
        Ok(Reply::PresentSheet(Box::new(PropertySheet::for_workflow(
            draft,
            Some(self.origin()),
        ))))
    }
    pub(in crate::controller) fn rack_workflow(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        rack: RackRef,
        kind: WorkflowKind,
    ) -> Result<Reply> {
        let mut context = self.workflow_context(playback, assets);
        context.rack = Some(rack);
        self.begin_workflow_with_context(playback, assets, kind, context)
    }

    pub(in crate::controller) fn modulation_form(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        node: Option<Id>,
        address: Option<ParamRef>,
    ) -> Result<Reply> {
        let mut ctx = self.workflow_context(playback, assets);
        ctx.node = node.or(ctx.node);
        ctx.mod_target = address.or(ctx.mod_target);
        if let Some(ParamRef::Macro { index }) = address {
            ctx.macro_slot = Some(index);
        }
        self.begin_workflow_with_context(playback, assets, WorkflowKind::Modulation, ctx)
    }

    pub(super) fn resolve_sheet(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        action: SheetAction,
        origin: Option<Navigation>,
    ) -> Result<Reply> {
        let project = playback.document().project();
        Ok(match action {
            SheetAction::Continue => Reply::Done,
            SheetAction::Cancel => Reply::Dismiss,
            SheetAction::Create(choice) => {
                let sheet = match choice {
                    Creation::Source(kind) => {
                        PropertySheet::material(Draft::new_source(kind, project), origin)
                    }
                    Creation::Derive => PropertySheet::material(
                        Draft::derive(self.workspace().selection().node()),
                        origin,
                    ),
                    Creation::Workflow(kind) => {
                        let draft = self.draft_for(
                            playback,
                            assets,
                            kind,
                            self.workflow_context(playback, assets),
                        )?;
                        PropertySheet::for_workflow(draft, origin)
                    }
                };
                Reply::PresentSheet(Box::new(sheet))
            }
            SheetAction::Submit(submission) => {
                Reply::SubmitSheet(Box::new(Submission::Material(submission)))
            }
            SheetAction::Workflow(outcome) => match outcome {
                WorkflowOutcome::ChooseSample => Reply::Browse(browser::BrowserTarget::Workflow),
                WorkflowOutcome::BrowseFolder => Reply::ChooseFolder,
                WorkflowOutcome::AuditionPreset(preset_id) => {
                    let (name, patch) = match &preset_id {
                        Some(id) => {
                            let preset = assets
                                .presets()
                                .entries()
                                .iter()
                                .find(|entry| &entry.id == id)
                                .context("Selected preset is no longer available")?;
                            (preset.name.clone(), preset.patch.clone())
                        }
                        None => {
                            let template = self
                                .overlays()
                                .workflow()
                                .and_then(WorkflowDraft::audition_template)
                                .context("Sound Rack draft missing")?;
                            (
                                template.default_preset_name().into(),
                                RackPatch::from_template(template),
                            )
                        }
                    };
                    Reply::Audition(AuditionRequest::Preset {
                        preset_id,
                        patch,
                        name,
                    })
                }
                WorkflowOutcome::Submit(plan) => {
                    Reply::SubmitSheet(Box::new(Submission::Workflow(plan)))
                }
                WorkflowOutcome::Continue => Reply::Done,
                WorkflowOutcome::Cancel => Reply::Dismiss,
            },
        })
    }
}
