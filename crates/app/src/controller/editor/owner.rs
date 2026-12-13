use super::*;

/// Narrow outcome of stepping or jumping inside the Arrangement event provenance overlay.
pub(in crate::controller) enum ProvenanceOutcome {
    Done,
    Visit(workspace::Visit),
    PlayOrStopPreview,
}

/// Narrow outcome of interacting with a single control row in an object deck.
pub(in crate::controller) enum ControlRowOutcome {
    Done,
    OpenCurrent,
    StepDiscrete { address: ParamRef, delta: i8 },
    Adjust(control::ControlAdjustOutcome),
}

/// Narrow outcome of `Select All` on the focused workspace context.
pub(in crate::controller) enum SelectAllOutcome {
    TakeAll,
    CopySelection,
    RadialTarget,
}

/// Narrow outcome of a normal-mode studio keystroke.
pub(in crate::controller) enum StudioKeyOutcome {
    Done,
    Studio(StudioCommand),
    NextTile(bool),
    ZoomFit,
    CancelLearn,
    Unlearn,
    Target(commands::TargetVerb, KeyModifiers),
    RadialTarget,
    Radial(RadialTarget, RadialOrigin),
    Select(SelectionEdit),
    Back,
}

/// Narrow outcome of a keystroke routed to the active modal sheet.
pub(in crate::controller) enum SheetKeyOutcome {
    Done,
    Dismiss,
    Message(&'static str),
    Form(authoring::SheetOutcome),
    SampleBrowser(browser::SampleBrowserKeyOutcome),
    PresetBrowser(preset_browser::PresetKeyOutcome),
    GrooveBrowser(groove_browser::GrooveKeyOutcome),
    SongProps(song_props::SongPropsOutcome),
    Palette(input::route::PaletteOutcome),
    FileHub(file_hub::Outcome),
    Picker(picker::PickerKeyOutcome),
    Provenance(ProvenanceOutcome),
    Help(state::HelpAction),
    Settings(input::overlays::SettingsOutcome),
    Inspect(input::overlays::InspectKeyOutcome),
}

/// Top-level keyboard route splitting strictly along responder ownership boundaries.
pub(in crate::controller) enum KeyRoute {
    Done,
    Stop,
    Chord(StudioCommand),
    Confirm(ConfirmVerb),
    Value(value_editor::ValueKeyOutcome),
    Radial(radial::exec::RadialOutcome),
    Sheet(SheetKeyOutcome),
    Layer(input::jam::LayerKeyOutcome),
    Live(input::alt::LiveKeyOutcome),
    Jam(input::jam::JamOutcome),
    Cancel(input::route::CancelOutcome),
    Bloom(phrase_bloom::BloomOutcome),
    Studio(StudioKeyOutcome),
}

pub(in crate::controller) struct SuspendedView {
    browser: state::SuspendedBrowser,
    cursor: Option<workspace::RackCheckpoint>,
}

impl SuspendedView {
    pub(in crate::controller) fn rack(&self) -> Option<Id> {
        self.browser.rack_view().map(|at| at.rack())
    }

    pub(in crate::controller) fn take_message(&mut self) -> String {
        self.browser.take_message()
    }

    pub(in crate::controller) fn restore(self, editor: &mut Editor) {
        if let Some(at) = self.cursor {
            editor.workspace.swap_rack_preview(at);
        }
        self.browser.resume(&mut editor.overlays);
    }
}

pub(in crate::controller) struct BrowserTrial {
    pub(in crate::controller) name: Option<String>,
    pub(in crate::controller) edit: Option<Edit>,
    pub(in crate::controller) checkpoint: Option<workspace::RackCheckpoint>,
}

/// Keyboard input, the addressed lenses and the overlay stack share focus.
pub struct Editor {
    workspace: WorkspaceController,
    overlays: OverlayStack,
    input: Input,
}

impl Editor {
    pub(in crate::controller) fn new(document: &Document) -> Self {
        let mut workspace = WorkspaceController::new(document.project());
        workspace.repair_focus(document);
        workspace.select_at_cursor(document.project());
        Self {
            workspace,
            overlays: OverlayStack::default(),
            input: Input::default(),
        }
    }

    pub fn workspace(&self) -> &WorkspaceController {
        &self.workspace
    }

    pub fn overlays(&self) -> &OverlayStack {
        &self.overlays
    }

    pub fn input(&self) -> &Input {
        &self.input
    }

    pub(in crate::controller) fn suspend_preview(
        &mut self,
        document: &Document,
    ) -> Result<Option<SuspendedView>> {
        let Some(browser) = self.overlays.suspend_browser(document)? else {
            return Ok(None);
        };
        let cursor = browser
            .rack_view()
            .and_then(|at| self.workspace.swap_rack_preview(at));
        Ok(Some(SuspendedView { browser, cursor }))
    }

    /// Refresh the picker against the new catalog. Only a visible browser
    /// can audition its resolved selection.
    pub(in crate::controller) fn reconcile_presets(
        &mut self,
        presets: &cadence_core::presets::PresetCatalog,
    ) -> bool {
        let Some(browser) = self.overlays.preset_browser_mut() else {
            return false;
        };
        browser.replace_entries(presets);
        true
    }

    pub(in crate::controller) fn choose_zone(
        &mut self,
        project: &Project,
        rack: Id,
        choice: workspace::ZoneChoice,
    ) -> Result<String> {
        self.workspace
            .select_zone(project, rack, choice, None)
            .context("Zone missing")?;
        self.workspace.reset_rack_controls(rack);
        self.workspace
            .zone_status(project, rack)
            .context("Rack missing")
    }

    pub(in crate::controller) fn start_sample_search(
        &mut self,
        document: &Document,
        target: browser::BrowserTarget,
    ) {
        let origin = self.workspace.navigation(matches!(
            self.overlays.top(),
            Some(ActiveOverlay::ArrangementInspect)
        ));
        let browser = browser::BrowserState::open(document, target, origin);
        self.overlays.open_browser(Box::new(browser));
    }

    pub(in crate::controller) fn sample_selection_result(&mut self, error: Option<String>) {
        if let Some(browser) = self.overlays.browser_mut() {
            if let Some(message) = error {
                browser.reject(message);
            } else {
                browser.selection_changed();
            }
        }
    }

    pub(in crate::controller) fn end_sample_search(&mut self, document: &Document, accepted: bool) {
        if let Some(browser) = self.overlays.take_browser() {
            if self.overlays.workflow().is_none() {
                let origin = if accepted {
                    Some(browser.original())
                } else {
                    browser.origin(document)
                };
                if let Some(origin) = origin {
                    self.restore_origin(document, origin);
                }
            }
        }
    }

    pub(in crate::controller) fn draft_sample(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        path: String,
        name: String,
        create: bool,
    ) -> Result<authoring::SheetOutcome> {
        let project = playback.document().project();
        let browser = self.overlays.take_browser().context("Browser missing")?;
        if create {
            let draft = WorkflowDraft::rack_with_sample(
                project,
                self.workflow_context(playback, assets),
                path,
                name,
                assets.presets(),
            );
            return Ok(authoring::SheetOutcome::PresentSheet(Box::new(
                PropertySheet::for_workflow(draft, Some(browser.original())),
            )));
        }
        let draft = self.overlays.workflow_mut().context("Rack draft missing")?;
        let next = draft.set_sample(project, path, name);
        self.resolve_sheet(
            playback,
            assets,
            crate::drafts::SheetAction::Workflow(next),
            None,
        )
    }

    pub(in crate::controller) fn open_preset_trial(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        rack: Id,
    ) -> Result<String> {
        let browser = preset_browser::PresetBrowserState::open(doc, &self.workspace, assets, rack)?;
        let label = format!("Presets · {}", browser.rack_name);
        self.workspace.select_rack(RackRef::Rack(rack));
        self.overlays
            .open_sheet(ActiveOverlay::PresetBrowser(Box::new(browser)));
        Ok(label)
    }

    pub(in crate::controller) fn open_groove_trial(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        device: Id,
    ) -> Result<String> {
        let browser = groove_browser::GrooveBrowserState::open(doc, assets, device)?;
        let label = format!("Filter Grooves · {}", browser.device_name);
        self.overlays
            .open_sheet(ActiveOverlay::GrooveBrowser(Box::new(browser)));
        Ok(label)
    }

    pub(in crate::controller) fn browser_trial(
        &self,
        document: &Document,
    ) -> Result<Option<BrowserTrial>> {
        use crate::state::ProjectBrowser;
        let Some(browser) = self.overlays.top().and_then(ActiveOverlay::project_browser) else {
            return Ok(None);
        };
        Ok(Some(match browser {
            ProjectBrowser::Preset(browser) => {
                let original = browser.session.checked_original(document)?;
                let selected = browser.selected_item();
                BrowserTrial {
                    name: selected.map(|row| row.name.clone()),
                    edit: selected
                        .filter(|row| row.preset.patch != original.patch)
                        .map(|row| Edit::UpdateRackVoice {
                            id: browser.rack_id,
                            voice: row.preset.patch.clone(),
                        }),
                    checkpoint: Some(original.rack_ui),
                }
            }
            ProjectBrowser::Groove(browser) => {
                let original = browser.session.checked_original(document)?;
                let selected = browser.selected_item();
                BrowserTrial {
                    name: selected.map(|row| row.name.clone()),
                    edit: selected
                        .filter(|row| !original.matches(row.id))
                        .map(|row| {
                            crate::param_ops::groove_edit(
                                document.authored_project(),
                                browser.device_id,
                                row.id,
                            )
                        })
                        .transpose()?,
                    checkpoint: None,
                }
            }
        }))
    }

    pub(in crate::controller) fn accept_trial(
        &mut self,
        project: &Project,
        at: Option<workspace::RackCheckpoint>,
        original: bool,
        name: Option<String>,
    ) {
        if let Some(at) = at {
            if let Some(patch) = project.voice_patch(at.rack()) {
                self.workspace.preview_rack_patch(at, patch);
            }
        }
        self.overlays.record_preview(original, name);
    }

    pub(in crate::controller) fn reject_trial(&mut self, error: String) {
        self.overlays.record_preview_error(error);
    }

    pub(in crate::controller) fn inspect_event(
        &self,
        document: &Document,
        event: Option<EventKey>,
    ) -> Result<Outcome> {
        let key = event
            .or_else(|| {
                self.workspace
                    .arrange()
                    .selected_event(document)
                    .map(|n| n.key)
            })
            .context("Select an evaluated note event")?;
        let inspection = self.workspace.inspect_arrangement_key(document, key)?;
        Ok(Outcome {
            inspection: Some(InspectionReport::ArrangementEvent(Box::new(inspection))),
            ..Outcome::default()
        })
    }

    pub(in crate::controller) fn open_arrangement_inspection(
        &mut self,
        document: &Document,
    ) -> Result<()> {
        let note = self
            .workspace
            .arrange()
            .selected_event(document)
            .context("No scheduled note at this song position")?;
        self.workspace.begin_inspection(note.key);
        self.overlays.open_sheet(ActiveOverlay::ArrangementInspect);
        Ok(())
    }

    pub(in crate::controller) fn provenance(
        &mut self,
        document: &Document,
        action: commands::dialog::ProvenanceAction,
    ) -> Result<ProvenanceOutcome> {
        use commands::dialog::ProvenanceAction::*;
        ensure!(
            matches!(self.overlays.top(), Some(ActiveOverlay::ArrangementInspect)),
            "Open event provenance first"
        );
        match action {
            Close => self.overlays.close_inspection(),
            Previous | Next => {
                let count = self.workspace.inspected_event(document)?.sources.len();
                let delta = if action == Next { 1 } else { -1 };
                let next = self
                    .workspace
                    .arrange()
                    .source_cursor
                    .saturating_add_signed(delta);
                self.workspace.select_source_row(next, count);
            }
            Source | Local => {
                let score = self.workspace.arrange();
                let key = score.event.context("No selected event")?;
                let source = (action == Source).then_some(score.source_cursor);
                return Ok(ProvenanceOutcome::Visit(workspace::Visit::EventMaterial {
                    key,
                    source,
                }));
            }
            Rack => {
                let note = self.workspace.inspected_event(document)?.note;
                return Ok(ProvenanceOutcome::Visit(workspace::Visit::Rack(
                    RackRef::Rack(note.rack),
                )));
            }
            TogglePlay => return Ok(ProvenanceOutcome::PlayOrStopPreview),
        }
        Ok(ProvenanceOutcome::Done)
    }

    pub(in crate::controller) fn show_score(
        &mut self,
        document: &Document,
        view: ArrangeView,
    ) -> Result<()> {
        let selected = self.workspace.arrange().event;
        let inspecting = matches!(self.overlays.top(), Some(ActiveOverlay::ArrangementInspect));
        self.workspace.open_score(inspecting)?;
        self.overlays.close_radial();
        self.input.enter_studio();
        self.workspace.set_score_view(view, selected);
        self.workspace.repair_score_event(document);
        Ok(())
    }

    pub(in crate::controller) fn select_event(
        &mut self,
        document: &Document,
        key: EventKey,
    ) -> Result<String> {
        let project = document.project();
        let note = cadence_core::arrangement_view::event_by_key(
            project,
            document.compiled(),
            document.flags(),
            key,
        )?
        .context("Scheduled event no longer exists")?;
        let previous = self.workspace.selection().node();
        let inspecting = matches!(self.overlays.top(), Some(ActiveOverlay::ArrangementInspect));
        self.workspace.open_score(inspecting)?;
        self.workspace.jump_to_event(&note);
        self.workspace.sync_mixer(project);
        self.workspace.follow_selection(project);
        self.align_input(project, previous);
        let span = project.bar_map().bar_at_step(u64::from(key.song_step));
        Ok(format!(
            "{} at bar {} · step {}",
            cadence_core::music::note_name(note.midi),
            span.bar + 1,
            u64::from(key.song_step) - span.start_step + 1
        ))
    }

    pub(in crate::controller) fn measure(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        inspection: view::InspectionViewport,
        panes: impl IntoIterator<Item = (layout::TileId, view::PaneCapacity)>,
    ) {
        let w = &mut self.workspace;
        if self.overlays.inspection_viewport() != inspection {
            let lines = if self.overlays.card_scroll().is_some_and(|row| row != 0) {
                self.overlays.inspection_lines(doc, w, assets)
            } else {
                Vec::new()
            };
            self.overlays.set_inspection_viewport(inspection, &lines);
        }
        for (tile, capacity) in panes {
            match capacity {
                view::PaneCapacity::Mixer(cap) => w.update_mixer_viewport(tile, cap),
                view::PaneCapacity::Macros { slots, bindings } => {
                    w.set_macros_viewport(tile, slots, bindings)
                }
                view::PaneCapacity::Bank(cap) => w.set_bank_viewport(tile, cap),
            }
        }
        w.invalidate_score_page();
        w.set_score_page_steps(w.arrange_page_steps(doc.project()));
    }

    pub(in crate::controller) fn navigate_card(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        motion: state::CardMove,
    ) {
        self.overlays
            .navigate_card(doc, &self.workspace, assets, motion)
    }

    pub(in crate::controller) fn sync_viewports(
        &mut self,
        project: &Project,
        mode: cadence_core::follow::FollowMode,
        clock: cadence_core::playback::PlaybackClock,
    ) {
        let score = self.workspace.score_state();
        let page = score.page(project, mode, clock, score.visible_bars(project));
        self.workspace.align_score_page(page.start);
        self.workspace.sync_mixer(project);
    }

    pub(in crate::controller) fn move_cursor(
        &mut self,
        document: &Document,
        parameters: Parameters<'_>,
        cursor: Cursor,
        heard: Option<u32>,
    ) -> workspace::CursorEffect {
        let previous = self.workspace.selection().node();
        let controls = matches!(cursor, Cursor::Control(_))
            .then(|| Controls::new(&self.workspace, parameters, document.flags()).rows());
        let effect = self.workspace.move_cursor(
            document,
            cursor,
            heard,
            controls.as_deref().unwrap_or_default(),
        );
        self.align_input(document.project(), previous);
        effect
    }

    pub(in crate::controller) fn control_row(
        &mut self,
        document: &Document,
        parameters: Parameters<'_>,
        row: usize,
        action: RowAction,
    ) -> Result<ControlRowOutcome> {
        use crate::controls::Adjustment;
        let rows = Controls::new(&self.workspace, parameters, document.flags()).rows();
        let Some(control) = rows.get(row) else {
            return Ok(ControlRowOutcome::Done);
        };
        let target = &control.target;
        if target
            .parameter()
            .is_some_and(|address| parameters.param_is_disabled_in_ui(address))
        {
            return Ok(ControlRowOutcome::Done);
        }
        let outcome = match action {
            RowAction::Open => ControlRowOutcome::OpenCurrent,
            RowAction::Reset => {
                ControlRowOutcome::Adjust(target.adjust(document, Adjustment::Reset)?)
            }
            RowAction::Click(_) if target.is_chain_item() || !target.steppable() => {
                ControlRowOutcome::OpenCurrent
            }
            RowAction::Click(delta) | RowAction::Drag(delta) => {
                if let Some(address) = target.parameter().filter(|address| {
                    matches!(action, RowAction::Click(_))
                        && address.is_discrete()
                        && !control.controlled
                }) {
                    ControlRowOutcome::StepDiscrete { address, delta }
                } else {
                    ControlRowOutcome::Adjust(target.adjust(
                        document,
                        Adjustment::Nudge {
                            direction: delta,
                            coarse: false,
                            repeat: self.input.drag().is_active(),
                        },
                    )?)
                }
            }
        };
        self.workspace.focus_control(&rows, row);
        Ok(outcome)
    }

    pub(in crate::controller) fn zoom_focused(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        zoom: workspace::Zoom,
    ) -> Option<String> {
        let target = pointer::ViewportTarget::tile(
            self.workspace.layout().focus(),
            self.workspace.focused_deck_kind()?,
        );
        self.workspace.zoom_at(
            playback,
            assets,
            target,
            workspace::ZoomChange::Horizontal(zoom),
        )
    }

    pub(in crate::controller) fn with_selection_sync<T>(
        &mut self,
        document: &Document,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let project = document.project();
        let before = self.workspace.selection();
        let result = f(self)?;
        if self.workspace.selection() != before {
            self.workspace.repair_score_event(document);
            self.workspace.sync_mixer(project);
            self.workspace.follow_selection(project);
            self.align_input(project, before.node());
        }
        Ok(result)
    }

    pub(in crate::controller) fn resolve_viewport_pointer(
        &mut self,
        op: pointer::ViewportOp,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<pointer::viewport::ViewportOutcome> {
        self.with_selection_sync(playback.document(), |ed| {
            Ok(if ed.overlays.is_empty() {
                op.resolve(&mut ed.workspace, playback, assets, &ed.input)
            } else {
                pointer::viewport::ViewportOutcome::Done
            })
        })
    }

    pub(in crate::controller) fn resolve_material_pointer(
        &mut self,
        op: pointer::MaterialOp,
        playback: &Playback,
    ) -> Result<pointer::material::MaterialOutcome> {
        self.with_selection_sync(playback.document(), |ed| {
            op.resolve(playback, &mut ed.workspace, &mut ed.overlays)
        })
    }

    pub(in crate::controller) fn resolve_score_pointer(
        &mut self,
        op: pointer::ScoreOp,
        document: &Document,
    ) -> Result<pointer::score::ScoreOutcome> {
        self.with_selection_sync(document, |ed| {
            let drag = ed.input.drag();
            op.resolve(document, &mut ed.workspace, drag)
        })
    }

    pub(in crate::controller) fn resolve_mixer_pointer(
        &mut self,
        op: pointer::MixerOp,
        document: &Document,
    ) -> Result<pointer::mixer::MixerOutcome> {
        self.with_selection_sync(document, |ed| {
            Ok(op.resolve(document.project(), &mut ed.workspace))
        })
    }

    pub(in crate::controller) fn resolve_chain_pointer(
        &mut self,
        op: pointer::ChainOp,
        document: &Document,
    ) -> Result<pointer::sound::ChainOutcome> {
        self.with_selection_sync(document, |ed| {
            op.resolve(document.project(), &mut ed.workspace)
        })
    }

    pub(in crate::controller) fn resolve_control_pointer(
        &mut self,
        op: pointer::ControlOp,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<pointer::control::ControlOutcome> {
        self.with_selection_sync(playback.document(), |ed| {
            let params = Parameters::for_edit(playback, assets, ed.workspace.arrange().step);
            op.resolve(params)
        })
    }

    pub(in crate::controller) fn resolve_drag_pointer(
        &mut self,
        op: pointer::DragOp,
        document: &Document,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
    ) -> Result<pointer::drag::DragOutcome> {
        self.with_selection_sync(document, |ed| {
            let drag = ed.input.drag();
            let stamp = if matches!(op, pointer::DragOp::ScrubRadialPetal { .. }) {
                ed.overlays
                    .stamp(document, assets, config, ed.workspace.arrange().event)
            } else {
                None
            };
            op.resolve(document, &mut ed.workspace, drag, stamp)
        })
    }

    pub(in crate::controller) fn resolve_lens_pointer(
        &mut self,
        op: pointer::LensOp,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<pointer::lens::LensOutcome> {
        self.with_selection_sync(playback.document(), |ed| {
            if !ed.overlays.is_empty() {
                return Ok(pointer::lens::LensOutcome::Done);
            }
            let drag = ed.input.drag();
            op.resolve(&mut ed.workspace, playback, assets, drag)
        })
    }

    pub(in crate::controller) fn resolve_performance_pointer(
        &mut self,
        op: pointer::PerformanceOp,
        document: &Document,
    ) -> Result<pointer::performance::PerformanceOutcome> {
        self.with_selection_sync(document, |ed| {
            op.resolve(
                document.project(),
                &mut ed.workspace,
                &mut ed.input,
                &ed.overlays,
            )
        })
    }

    pub(in crate::controller) fn resolve_overlay_pointer(
        &mut self,
        op: pointer::OverlayOp,
        playback: &Playback,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
    ) -> Result<pointer::overlay::OverlayOutcome> {
        self.with_selection_sync(playback.document(), |ed| {
            op.resolve(
                &mut ed.overlays,
                &mut ed.workspace,
                playback,
                assets,
                config,
            )
        })
    }

    pub(in crate::controller) fn ring_gesture(
        &mut self,
        op: pointer::RingOp,
    ) -> radial::exec::RadialOutcome {
        self.overlays.ring_gesture(op)
    }

    pub(in crate::controller) fn accept_copy(&mut self, clip: clipboard::Clip) {
        self.workspace.copy(clip);
    }

    pub(in crate::controller) fn select_all(
        &mut self,
        project: &Project,
    ) -> Result<SelectAllOutcome> {
        if self.take_focused() {
            return Ok(SelectAllOutcome::TakeAll);
        }
        if self.workspace.pattern_canvas_focused() {
            self.workspace.select_all_pattern_visual(project)?;
        } else if self.workspace.on_placements() {
            self.workspace.select_all_arrange_visual(project);
        } else {
            return Ok(SelectAllOutcome::RadialTarget);
        }
        Ok(SelectAllOutcome::CopySelection)
    }

    pub(in crate::controller) fn observe_pointer(
        &mut self,
        observation: pointer::PointerObservation,
    ) {
        self.workspace.observe(observation);
    }

    pub(in crate::controller) fn lose_focus(&mut self, key_pie: bool) -> bool {
        self.workspace.observe(pointer::PointerObservation::Leave);
        self.input.take_lane_layer();
        if key_pie && matches!(self.overlays.top(), Some(ActiveOverlay::Radial(_))) {
            self.overlays.close_radial();
            return true;
        }
        false
    }

    pub(in crate::controller) fn begin_drag(&mut self, revision: u64) {
        self.input.begin_drag(revision);
    }

    pub(in crate::controller) fn end_drag(&mut self) {
        self.input.end_drag();
    }

    pub(in crate::controller) fn finish_pointer(
        &mut self,
        before: u64,
        after: u64,
        anchors: Option<workspace::ViewportAnchors>,
    ) {
        self.input.observe_drag(before, after);
        if let Some(before) = anchors {
            self.workspace.follow_changed_cursors(&before);
        }
    }

    pub(in crate::controller) fn consume_lane_layer(&mut self) {
        self.input.take_lane_layer();
    }

    pub(in crate::controller) fn reframe(
        &mut self,
        document: &Document,
        assets: &AssetCatalogs,
        op: WorkspaceOp,
    ) -> Result<workspace::TileUpdate> {
        use workspace::TileUpdate;
        if matches!(op, WorkspaceOp::OpenSoundRack { .. }) && !self.overlays.is_empty() {
            return Ok(TileUpdate::Unchanged);
        }
        let before = self.workspace.selection().node();
        let inspecting = matches!(self.overlays.top(), Some(ActiveOverlay::ArrangementInspect));
        let result = self.workspace.reframe(document, assets, op, inspecting)?;
        if matches!(result, TileUpdate::Focus(_)) {
            self.workspace.repair_score_event(document);
            self.align_input(document.project(), before);
        }
        Ok(result)
    }

    pub(in crate::controller) fn visit(
        &mut self,
        document: &Document,
        destination: workspace::Visit,
        params: Parameters<'_>,
    ) -> Result<Option<workspace::Visited>> {
        let prev = if matches!(
            destination,
            workspace::Visit::Node(_) | workspace::Visit::NewMaterial { .. }
        ) {
            None
        } else {
            self.workspace.selection().node()
        };
        let inspecting = matches!(self.overlays.top(), Some(ActiveOverlay::ArrangementInspect));
        let filter_source = matches!(destination, workspace::Visit::FilterSource(_));
        let moved =
            self.workspace
                .visit(document, destination, params.live_values(), inspecting)?;
        if filter_source && moved.is_some() {
            let rows = Controls::new(&self.workspace, params, document.flags()).rows();
            if let Some(cursor) = rows
                .iter()
                .position(|c| matches!(c.target, ControlTarget::FilterEnvSource(_)))
            {
                self.workspace.focus_control(&rows, cursor);
            }
        }
        if moved.is_some() {
            if inspecting {
                self.overlays.close_inspection();
            }
            self.workspace.repair_score_event(document);
            self.align_input(document.project(), prev);
        }
        Ok(moved)
    }

    fn align_input(&mut self, project: &Project, previous: Option<Id>) {
        let Some(node) = self
            .workspace
            .selection()
            .node()
            .filter(|node| Some(*node) != previous)
        else {
            return;
        };
        let context = self.workspace.material_context(project);
        if !matches!(project.node_type(node), Ok(NodeType::Notes))
            || !navigation::node_notes_empty(project, node, context.placement())
        {
            return;
        }
        if let Ok(Some(rack)) = context.destination() {
            if let Some(kit) = navigation::kit_zone_layout(project, rack) {
                self.input.align_kit_octave(kit, true);
            }
        }
    }

    pub(in crate::controller) fn accept_edit(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        previous: Option<&Project>,
        result: workspace::EditResult,
    ) -> Option<workspace::Visit> {
        let document = playback.document();
        let old = self.workspace.selection().node();
        if let Some(previous) = previous {
            self.workspace.rebind_project(previous, playback, assets);
        }
        let visit = self.workspace.accept_edit(document, previous, result);
        self.align_input(document.project(), old);
        visit
    }

    pub(in crate::controller) fn restore_history(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        previous: &Project,
        saved: Option<workspace::Selection>,
        step: HistoryStep,
    ) {
        let document = playback.document();
        let project = document.project();
        let old = self.workspace.selection().node();
        self.workspace.rebind_project(previous, playback, assets);
        self.workspace.activate_focused_lens(project);
        let restored = saved.is_some_and(|selection| {
            self.workspace
                .restore_history_selection(selection, project, previous, step)
        });
        self.workspace.repair_focus(document);
        if !restored
            && self.workspace.arrange_canvas_focused()
            && self.workspace.selection().lane().is_some()
        {
            self.workspace.select_at_cursor(project);
        }
        self.align_input(project, old);
    }

    pub(in crate::controller) fn accept_recovery(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        previous: &Project,
    ) {
        let document = playback.document();
        self.dismiss_transient_modals();
        self.workspace.rebind_project(previous, playback, assets);
        self.workspace.repair_focus(document);
        if self.workspace.arrange_canvas_focused() && self.workspace.selection().lane().is_some() {
            self.workspace.select_at_cursor(document.project());
        }
    }

    pub(in crate::controller) fn navigate(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        motion: navigation::Motion,
    ) -> navigation::NavigateOutcome {
        let previous = self.workspace.selection().node();
        let outcome = self.workspace.navigate(doc, assets, motion);
        self.workspace.follow_selection(doc.project());
        self.align_input(doc.project(), previous);
        outcome
    }

    pub(in crate::controller) fn reveal_parameter(
        &mut self,
        doc: &Document,
        params: Parameters<'_>,
        target: ParamRef,
    ) {
        self.workspace.reveal_parameter(doc, params, target);
    }

    pub(in crate::controller) fn select_score_block(
        &mut self,
        project: &Project,
        id: Id,
        step: u32,
    ) -> Result<()> {
        self.workspace.focus_score_block(project, id, step)?;
        self.workspace.follow_selection(project);
        Ok(())
    }

    pub(in crate::controller) fn bank_audition(
        &mut self,
        doc: &Document,
        lane: usize,
        slot: usize,
    ) -> Result<input::decks::BankVerbOutcome> {
        let before = self.workspace.selection().node();
        if self
            .workspace
            .focus_bank_slot(doc.project(), workspace::BankTarget::Slot { lane, slot })
            .is_none()
        {
            return Ok(input::decks::BankVerbOutcome::Done);
        }
        self.align_input(doc.project(), before);
        self.bank_verb(doc, commands::TargetVerb::AuditionTarget, false)
    }

    pub(in crate::controller) fn inspect_node_card(
        &mut self,
        project: &Project,
        id: Id,
    ) -> Result<&'static str> {
        ensure!(project.node(id).is_some(), "Material missing");
        self.workspace.select_node(Some(id));
        Ok(self.open_card_overlay(OverlayCard::Inspect, 0))
    }

    pub(in crate::controller) fn show_radial(&mut self, state: RadialMenuState) {
        self.overlays.open_radial(state)
    }

    pub(in crate::controller) fn enter_binding_ring(
        &mut self,
        child: RadialRing,
    ) -> Option<String> {
        let state = self.overlays.radial_mut()?;
        let title = child.title.clone();
        state.push(child);
        Some(title)
    }

    pub(in crate::controller) fn scrub_petal(
        &mut self,
        index: usize,
        norm: f32,
    ) -> radial::exec::RadialOutcome {
        self.overlays.scrub(index, norm)
    }

    pub(in crate::controller) fn dismiss_transport_menu(&mut self) {
        use RadialLeader::*;
        if matches!(
            self.overlays.radial().and_then(RadialMenuState::leader),
            Some(Go | Transport | Window | Stage)
        ) {
            self.overlays.close_radial();
        }
    }

    pub(in crate::controller) fn close_stage_review(&mut self) {
        if self
            .overlays
            .radial()
            .is_some_and(RadialMenuState::reviewing_stage)
        {
            self.overlays.close_radial();
        }
    }

    /// Resume the exact lens and reader that opened the sheet.
    pub(in crate::controller) fn restore_origin(
        &mut self,
        document: &Document,
        origin: Navigation,
    ) -> bool {
        let before = self.workspace.selection().node();
        let restored = self
            .workspace
            .restore_navigation(origin, document.project());
        self.workspace.suppress_cross_deck_hover();
        if restored.inspecting {
            self.overlays.open_sheet(ActiveOverlay::ArrangementInspect);
        }
        self.workspace.repair_focus(document);
        self.align_input(document.project(), before);
        restored.moved
    }

    pub(in crate::controller) fn close_workflow(&mut self, document: &Document) -> bool {
        let origin = self.overlays.take_top_origin();
        self.overlays.close_properties();
        origin.is_some_and(|at| self.restore_origin(document, at))
    }

    pub(in crate::controller) fn dismiss_recording_recovery(&mut self, ticket: &RecordingWrite) {
        if matches!(self.overlays.confirm(), Some(ConfirmAction::RecoverRecording(previous)) if previous == ticket)
        {
            self.overlays.take_confirm();
        }
    }

    pub(in crate::controller) fn finish_take_load(&mut self) {
        self.overlays.close_file_hub();
    }

    pub(in crate::controller) fn open_panel_module(
        &mut self,
        project: &Project,
        rack: Id,
        module: u16,
    ) -> Option<String> {
        self.workspace
            .focus_panel_module(project, rack, module)
            .map(|name| format!("Panel · {name}"))
    }

    pub(super) fn edit_patch_cable(
        &mut self,
        project: &Project,
        rack: Id,
        zone: u16,
        cable: u16,
    ) -> Result<ParamRef> {
        ensure!(
            self.workspace
                .select_patchbay_cable(project, rack, zone, cable),
            "Cable or zone changed"
        );
        Ok(ParamRef::Cable { rack, zone, cable })
    }

    pub(in crate::controller) fn open_picker(&mut self, picker: picker::Picker) -> String {
        picker.present(&mut self.overlays)
    }

    pub(in crate::controller) fn seek_sample(&mut self, frame: usize, frames: usize) {
        self.workspace.seek_sample(frame, frames);
    }
    pub(in crate::controller) fn change_sample_setting(
        &mut self,
        setting: workspace::SampleSetting,
    ) -> String {
        self.workspace.apply_sample_setting(setting)
    }
    pub(in crate::controller) fn begin_key(&mut self, key: KeyEvent) -> input::KeyOrigin {
        input::KeyOrigin::begin(&self.workspace, &mut self.overlays, key)
    }
    pub(in crate::controller) fn finish_key(&mut self, origin: input::KeyOrigin) {
        origin.finish(&mut self.workspace, &mut self.overlays);
    }

    pub(in crate::controller) fn route_press(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        hardware: &Hardware,
        key: KeyEvent,
        sustain: bool,
    ) -> Result<KeyRoute> {
        use commands::{dialog, resolve_chord_binding, resolve_confirm_binding};
        use ResponderId::*;
        let repeat = key.kind == KeyEventKind::Repeat;
        if key.code == KeyCode::Home {
            return Ok(if repeat {
                KeyRoute::Done
            } else {
                KeyRoute::Stop
            });
        }
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && alt {
            return Ok(KeyRoute::Done);
        }
        let project = playback.document().project();
        let bindings = self.bindings(project, hardware.capture());
        let owner = bindings.responder();
        if !matches!(owner, Confirm | ValueEntry | SheetTextCapture) {
            let enabled = !ctrl
                && (self.overlays.is_empty()
                    || self
                        .overlays
                        .radial()
                        .is_some_and(RadialMenuState::reviewing_stage));
            if let Some(outcome) = self.input.layer_key(project, key, enabled) {
                return Ok(KeyRoute::Layer(outcome));
            }
        }
        if ctrl {
            if let Some(binding) = resolve_chord_binding(bindings.chord, key) {
                return Ok(if repeat && !binding.repeatable {
                    KeyRoute::Done
                } else {
                    KeyRoute::Chord(binding.verb)
                });
            }
        }
        match owner {
            Confirm => Ok(resolve_confirm_binding(key.code)
                .filter(|b| !ctrl && !alt && (!repeat || b.repeatable))
                .map_or(KeyRoute::Done, |b| KeyRoute::Confirm(b.verb))),
            ValueEntry => Ok(KeyRoute::Value(self.handle_value(playback, assets, key))),
            Radial => Ok(KeyRoute::Radial(self.overlays.radial_key(key))),
            SheetTextCapture | ModalSheet if alt => Ok(KeyRoute::Done),
            SheetTextCapture | ModalSheet => self
                .sheet_key(playback, assets, hardware.config(), key)
                .map(KeyRoute::Sheet),
            Jam | ActiveDeck if alt => self
                .input
                .live_key(project, &self.workspace, key)
                .map(KeyRoute::Live),
            Jam | ActiveDeck if ctrl => Ok(KeyRoute::Done),
            Jam => self.input.jam_key(project, key, sustain).map(KeyRoute::Jam),
            ActiveDeck if key.code == dialog::CANCEL => Ok(KeyRoute::Cancel(
                self.workspace.cancel_workspace(playback, bindings.learning),
            )),
            ActiveDeck => {
                if let Some(action) = bindings.bloom.and_then(|b| b.action(key)) {
                    return Ok(KeyRoute::Bloom(self.workspace.bloom_action(action)));
                }
                self.studio_key(playback.document(), assets, bindings, key)
                    .map(KeyRoute::Studio)
            }
        }
    }

    pub(in crate::controller) fn toggle_composition(&mut self, project: &Project) -> String {
        self.workspace.toggle_phrase_bloom(project)
    }

    fn studio_key(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        bindings: Bindings,
        key: KeyEvent,
    ) -> Result<StudioKeyOutcome> {
        use commands::NormalVerb::*;
        if commands::unlearns_midi(bindings.learning, key) {
            return Ok(StudioKeyOutcome::Unlearn);
        }
        let Some(binding) = bindings
            .studio_binding(key)
            .filter(|b| key.kind != KeyEventKind::Repeat || b.repeatable)
        else {
            return Ok(StudioKeyOutcome::Done);
        };
        Ok(match binding.verb {
            Studio(cmd) => StudioKeyOutcome::Studio(cmd),
            CycleFocusNext | CycleFocusPrev => {
                StudioKeyOutcome::NextTile(binding.verb == CycleFocusNext)
            }
            FitFrameZoom => StudioKeyOutcome::ZoomFit,
            Target(commands::TargetVerb::MidiLearn) if bindings.learning => {
                StudioKeyOutcome::CancelLearn
            }
            Target(verb) => StudioKeyOutcome::Target(verb, key.modifiers),
            OpenTargetPie => StudioKeyOutcome::RadialTarget,
            OpenLeader(leader) => StudioKeyOutcome::Radial(
                RadialTarget::Leader(leader),
                self.workspace.radial_origin(),
            ),
            OpenSearch => {
                let origin = self.workspace.navigation(false);
                self.reframe(doc, assets, WorkspaceOp::OpenDeck(DeckKind::Bank))?;
                self.workspace.focus_bank_pane(crate::BankPane::Material);
                self.overlays.open_sheet(ActiveOverlay::Search {
                    query: input::MaterialQuery::default(),
                    origin: Box::new(origin),
                });
                StudioKeyOutcome::Done
            }
            GoBack
                if self.workspace.pattern_canvas_focused()
                    && self.workspace.has_pattern_multi_selection() =>
            {
                StudioKeyOutcome::Select(SelectionEdit::DeleteMaterial)
            }
            GoBack
                if self.workspace.arrange_canvas_focused()
                    && self.workspace.has_arrange_multi_selection() =>
            {
                StudioKeyOutcome::Select(SelectionEdit::DeletePlacements)
            }
            GoBack => StudioKeyOutcome::Back,
        })
    }

    pub(in crate::controller) fn pointed_subject(
        &mut self,
        doc: &Document,
        assets: &AssetCatalogs,
        parameters: Parameters<'_>,
    ) -> Option<pointer::lens::RevealOutcome> {
        let Some(hit) = self.workspace.hovered_context() else {
            return Some(pointer::lens::RevealOutcome::Done);
        };
        let previous = self.workspace.selection().node();
        let outcome = hit.reveal(&mut self.workspace, doc, assets, parameters, &self.input);
        self.align_input(doc.project(), previous);
        outcome
    }

    fn sheet_key(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
        key: KeyEvent,
    ) -> Result<SheetKeyOutcome> {
        use commands::dialog;
        let document = playback.document();
        let fields = value_editor::Fields::new(playback, &self.workspace, assets);
        let cancel = key.code == dialog::CANCEL;
        let chord = key.modifiers.contains(KeyModifiers::CONTROL);
        let text = !chord
            || (self.top_overlay_captures_text()
                && commands::normalize_chord_key(key) == (commands::CLEAR_TEXT, false));
        match self.overlays.top() {
            Some(ActiveOverlay::Properties(_)) => self
                .property_key(playback, assets, key)
                .map(SheetKeyOutcome::Form),
            Some(ActiveOverlay::Browser(_)) => Ok(SheetKeyOutcome::SampleBrowser(
                self.overlays
                    .browser_mut()
                    .context("Browser closed")?
                    .handle_key(key, assets),
            )),
            Some(ActiveOverlay::PresetBrowser(_)) => Ok(SheetKeyOutcome::PresetBrowser(
                self.overlays
                    .preset_browser_mut()
                    .context("Preset browser closed")?
                    .handle_key(key),
            )),
            Some(ActiveOverlay::GrooveBrowser(_)) => Ok(SheetKeyOutcome::GrooveBrowser(
                self.overlays
                    .groove_browser_mut()
                    .context("Groove browser closed")?
                    .handle_key(key),
            )),
            Some(ActiveOverlay::SongProperties(_)) => self
                .overlays
                .song_props_mut()
                .context("Song properties closed")?
                .handle_key(playback, &fields, key)
                .map(SheetKeyOutcome::SongProps),
            Some(ActiveOverlay::Palette(_)) => {
                let selection = self
                    .overlays
                    .palette_mut()
                    .context("Palette closed")?
                    .handle_key(key);
                Ok(SheetKeyOutcome::Palette(
                    self.overlays.palette_selection(selection),
                ))
            }
            Some(ActiveOverlay::FileHub(_)) => self
                .overlays
                .file_hub_mut()
                .context("File Hub closed")?
                .handle_key(document, key)
                .map(SheetKeyOutcome::FileHub),
            Some(ActiveOverlay::Picker(_)) => self
                .overlays
                .handle_picker(document.project(), &self.workspace, key)
                .map(SheetKeyOutcome::Picker),
            Some(ActiveOverlay::ArrangementInspect) => match dialog::ProvenanceAction::resolve(key)
            {
                Some(action) => self
                    .provenance(document, action)
                    .map(SheetKeyOutcome::Provenance),
                None => Ok(SheetKeyOutcome::Done),
            },
            Some(
                ActiveOverlay::Card { .. } | ActiveOverlay::Settings | ActiveOverlay::Search { .. },
            ) if !text => Ok(SheetKeyOutcome::Done),
            Some(ActiveOverlay::Search { .. }) if cancel => Ok(SheetKeyOutcome::Dismiss),
            Some(ActiveOverlay::Search { .. }) => {
                self.overlays
                    .search_key(&mut self.workspace, document.project(), key);
                Ok(SheetKeyOutcome::Done)
            }
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                if cancel {
                    return Ok(if self.overlays.cancel_help_search() {
                        SheetKeyOutcome::Done
                    } else {
                        SheetKeyOutcome::Dismiss
                    });
                }
                Ok(SheetKeyOutcome::Help(self.overlays.help_key(key)))
            }
            Some(ActiveOverlay::Settings) => {
                if cancel {
                    return Ok(if self.overlays.finish_directory() {
                        SheetKeyOutcome::Message("Directory entry cancelled")
                    } else {
                        SheetKeyOutcome::Dismiss
                    });
                }
                let op = self.overlays.handle_settings_key(config, key);
                self.overlays
                    .settings_intent(&fields, config, op)
                    .map(SheetKeyOutcome::Settings)
            }
            Some(ActiveOverlay::Card { .. }) if cancel => Ok(SheetKeyOutcome::Dismiss),
            Some(ActiveOverlay::Card { .. }) => {
                Ok(SheetKeyOutcome::Inspect(self.overlays.inspect_key(key)))
            }
            Some(
                ActiveOverlay::Confirm(_) | ActiveOverlay::ValueInput(_) | ActiveOverlay::Radial(_),
            )
            | None => Ok(SheetKeyOutcome::Done),
        }
    }
    pub(in crate::controller) fn handle_value(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        key: KeyEvent,
    ) -> value_editor::ValueKeyOutcome {
        let fields = value_editor::Fields::new(playback, &self.workspace, assets);
        self.overlays.handle_value_input(&fields, key)
    }

    pub(in crate::controller) fn present_value(
        &mut self,
        field: Box<value_editor::ValueInput>,
        project: &Project,
    ) -> bool {
        let pause = field.focus(&mut self.workspace, project);
        self.overlays.open_value_input(field);
        pause
    }

    pub(in crate::controller) fn finish_value(&mut self, result: &Result<Outcome>) {
        match result {
            Ok(_) => {
                self.overlays.take_value_input();
            }
            Err(error) => self.overlays.reject_value(&format!("{error:#}")),
        }
    }

    pub(in crate::controller) fn dismiss(&mut self, document: &Document) -> state::Dismissal {
        use state::Dismissal;
        match self.overlays.dismiss() {
            Dismissal::RestoreWorkflow => {
                self.close_workflow(document);
                Dismissal::RestoreWorkflow
            }
            Dismissal::RestoreSearch => {
                if let Some((_, origin)) = self.overlays.take_search() {
                    self.restore_origin(document, origin);
                }
                Dismissal::Done
            }
            other => other,
        }
    }

    pub(in crate::controller) fn set_performance_mode(
        &mut self,
        project: &Project,
        enabled: bool,
    ) -> String {
        self.dismiss_transient_modals();
        if !enabled {
            self.input.enter_studio();
            return "Left Jam".into();
        }
        self.input.enter_jam();
        self.workspace.set_bloom_active(false);
        let rack = self.jam_rack(project);
        if let Some(layout) = rack.and_then(|id| navigation::kit_zone_layout(project, id)) {
            self.input.align_kit_octave(layout, false);
        }
        rack.and_then(|id| project.rack(id))
            .map_or_else(|| "Jam".into(), |r| format!("Jam · notes play {}", r.name))
    }

    pub(in crate::controller) fn property_key(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        key: KeyEvent,
    ) -> Result<authoring::SheetOutcome> {
        let sheet = self
            .overlays
            .properties_mut()
            .context("Property sheet missing")?;
        let action = sheet.handle_key(playback.document().project(), key);
        self.form_result(playback, assets, action)
    }

    pub(in crate::controller) fn form_result(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        action: crate::drafts::SheetAction,
    ) -> Result<authoring::SheetOutcome> {
        let origin = if matches!(action, crate::drafts::SheetAction::Create(_)) {
            self.overlays.take_top_origin()
        } else {
            None
        };
        self.resolve_sheet(playback, assets, action, origin)
    }

    pub(in crate::controller) fn sheet_outcome(&mut self, error: Option<&str>) {
        match error {
            Some(message) => {
                if let Some(sheet) = self.overlays.properties_mut() {
                    sheet.set_error(message.into());
                }
            }
            None => self.overlays.close_properties(),
        }
    }

    pub(in crate::controller) fn apply_workflow_sample_folder(
        &mut self,
        path: PathBuf,
    ) -> Result<String> {
        let draft = self
            .overlays
            .workflow_mut()
            .context("No active workflow draft awaiting a sample folder")?;
        let display = path.to_string_lossy().into_owned();
        draft.set_sample_folder(display.clone())?;
        Ok(format!(
            "Selected sample folder {display} · ready to import"
        ))
    }

    pub(in crate::controller) fn show_properties(&mut self, sheet: Box<PropertySheet>) -> String {
        let message = sheet.workflow().map_or_else(
            || sheet.mode_name().to_string(),
            |draft| draft.kind().title().to_owned(),
        );
        self.input.enter_studio();
        self.overlays.open_sheet(ActiveOverlay::Properties(sheet));
        message
    }

    pub(in crate::controller) fn open_card_overlay(
        &mut self,
        kind: OverlayCard,
        scroll: usize,
    ) -> &'static str {
        let label = match kind {
            OverlayCard::Help => "Help",
            OverlayCard::Inspect => "Material dependencies",
            OverlayCard::Assets => "Sample readiness",
        };
        self.overlays
            .open_sheet(ActiveOverlay::Card { kind, scroll });
        label
    }

    pub(in crate::controller) fn open_help_overlay(
        &mut self,
        entries: Vec<view::HelpEntry>,
        tab: Option<HelpTab>,
        scroll: usize,
    ) -> &'static str {
        let scroll = self.overlays.prepare_help(entries, tab, scroll);
        self.open_card_overlay(OverlayCard::Help, scroll)
    }

    pub(in crate::controller) fn open_song_properties(
        &mut self,
        project: &Project,
        row: SongPropRow,
        edit_title: bool,
    ) -> &'static str {
        let sheet = song_props::SongPropertiesState::new(project, row, edit_title);
        let label = if sheet.editing_title() {
            "Rename Song"
        } else {
            "Song Properties"
        };
        self.overlays
            .open_sheet(ActiveOverlay::SongProperties(sheet));
        label
    }

    pub(in crate::controller) fn accept_configuration(
        &mut self,
        doc: &Document,
        layout: workspace::ConfiguredLayout,
        config: &cadence_core::config::UserConfig,
    ) {
        let before = self.workspace.selection().node();
        self.workspace.apply_config_layout(doc.project(), layout);
        self.overlays.repair_settings(config);
        self.align_input(doc.project(), before)
    }

    pub(in crate::controller) fn finish_setting_directory(
        &mut self,
        config: &cadence_core::config::UserConfig,
    ) {
        self.overlays.finish_directory();
        self.overlays.repair_settings(config)
    }

    pub(in crate::controller) fn open_settings_row(
        &mut self,
        row: SettingsCoreRow,
    ) -> &'static str {
        self.overlays.open_settings(row);
        "Settings"
    }

    pub(in crate::controller) fn toggle_fold(&mut self, project: &Project) -> String {
        self.workspace.toggle_fold_shared_lanes(project)
    }

    pub(in crate::controller) fn rack_tab(
        &mut self,
        project: &Project,
        tab: RackTab,
    ) -> &'static str {
        self.workspace.show_rack_tab(project, tab);
        match tab {
            RackTab::Patchbay => "Rack · Patchbay · Drag between ports to connect",
            RackTab::Panel => "Rack · Panel",
            RackTab::Zones => "Rack · Zones",
        }
    }

    pub(in crate::controller) fn graph_mode(&mut self, mode: GraphMode) -> &'static str {
        self.workspace.change_graph_mode(mode);
        match mode {
            GraphMode::Signal => "Signal Graph · sound routing",
            GraphMode::Composition => "Composition Graph · material relationships",
        }
    }

    pub(in crate::controller) fn open_palette(&mut self, state: commands::palette::PaletteState) {
        self.overlays
            .open_sheet(ActiveOverlay::Palette(Box::new(state)));
    }

    pub(in crate::controller) fn issue_dialog(
        &mut self,
        doc: &Document,
        context: file_hub::DialogContext,
        target: file_hub::DialogTarget,
    ) -> Result<Outcome> {
        let request = target.issue(&mut self.overlays, doc, context)?;
        Ok(Outcome {
            file_dialog: Some(request),
            ..Outcome::default()
        })
    }
    pub(in crate::controller) fn consume_dialog(
        &mut self,
        request: &FileDialogRequest,
        context: file_hub::DialogContext,
        path: Option<PathBuf>,
    ) -> Result<file_hub::DialogOutcome> {
        request.consume(&mut self.overlays, &context, path)
    }
    pub(in crate::controller) fn accept_dialog_path(&mut self, path: &Path) {
        if let Some(hub) = self.overlays.file_hub_mut() {
            hub.accept_dialog_path(path)
        }
    }

    pub(in crate::controller) fn browse_files(
        &mut self,
        source: &file_hub::Listing<'_>,
        change: file_hub::Navigation,
    ) -> Result<file_hub::Outcome> {
        self.overlays.navigate_files(source, change)
    }

    pub(in crate::controller) fn finish_import(&mut self) {
        self.overlays.close_file_hub()
    }

    pub(in crate::controller) fn open_file_hub(&mut self, hub: file_hub::FileHubState) {
        self.overlays
            .open_sheet(ActiveOverlay::FileHub(Box::new(hub)));
    }

    pub(in crate::controller) fn complete_project_save(
        &mut self,
    ) -> Option<confirmation::AfterProjectSave> {
        self.overlays
            .take_file_hub()
            .and_then(|mut hub| hub.take_after_save())
    }

    pub(in crate::controller) fn confirm(
        &mut self,
        verb: ConfirmVerb,
        durable: &DurableDocument<'_>,
        takes: &TakeSession,
    ) -> Result<Option<confirmation::Decision>> {
        self.overlays.decide(verb, durable, takes)
    }

    pub(in crate::controller) fn open_confirm_overlay(&mut self, action: ConfirmAction) {
        self.overlays.open_confirm(action);
    }

    pub(in crate::controller) fn dismiss_transient_modals(&mut self) {
        self.input.end_drag();
        self.overlays.clear();
        self.input.enter_studio();
        self.workspace.set_bloom_active(false);
    }

    pub(in crate::controller) fn reset_document(&mut self, document: &Document) {
        self.workspace.reset_for_document(document.project());
        self.dismiss_transient_modals();
        self.input.reset_document_context();
        self.workspace.repair_focus(document);
        self.workspace.select_at_cursor(document.project());
    }
}
