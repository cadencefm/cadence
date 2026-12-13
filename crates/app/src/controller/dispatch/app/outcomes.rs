//! Narrow typed outcome executors connecting pure `Editor` resolution to `App`'s
//! capability-scoped transitions. Every subsystem's outcome type restricts what
//! transitions it can request at compile time.
use super::*;
use crate::controller::dispatch::SelectionEdit;
use crate::controller::editor::{
    authoring::SheetOutcome,
    browser::{BrowserActionOutcome, SampleBrowserKeyOutcome},
    control::{ControlAdjustOutcome, ControlOpenOutcome},
    file_hub::DialogOutcome,
    groove_browser::GrooveKeyOutcome,
    input::{
        alt::LiveKeyOutcome,
        decks::{BankVerbOutcome, DeviceVerbOutcome, GraphVerbOutcome},
        jam::{JamOutcome, LayerKeyOutcome},
        manipulate::{SampleVerbOutcome, SwitchAction},
        overlays::{InspectKeyOutcome, SettingsOutcome},
        route::{CancelOutcome, PaletteOutcome},
    },
    links::{LinkChooseOutcome, ParamFollow},
    macros::MacroVerbOutcome,
    navigation::{NavigateOutcome, OpenCurrentOutcome},
    owner::{ControlRowOutcome, KeyRoute, ProvenanceOutcome, SheetKeyOutcome, StudioKeyOutcome},
    picker::{ChooseOutcome, GraphCableOutcome, PickOutcome, PickerKeyOutcome},
    pointer::{
        control::ControlOutcome,
        drag::DragOutcome,
        graph::GraphOutcome,
        lens::{LensOutcome, RevealOutcome},
        material::MaterialOutcome,
        mixer::MixerOutcome,
        overlay::OverlayOutcome,
        performance::PerformanceOutcome,
        score::ScoreOutcome,
        sound::{ChainOutcome, SoundOutcome},
        viewport::ViewportOutcome,
    },
    preset_browser::PresetKeyOutcome,
    rack::PatchOutcome,
    radial::exec::RadialOutcome,
    sample_deck::SampleOutcome,
    song_props::SongPropsOutcome,
    value_editor::{SampleInputStart, ValueKeyOutcome, ValuePrompt, ValueSubmission},
    RowAction,
};
use crate::phrase_bloom::BloomOutcome;

impl App {
    pub(super) fn run_pointer(
        &mut self,
        scrolling: bool,
        is_drag: bool,
        run: impl FnOnce(&mut Self) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let anchors = (!scrolling).then(|| self.editor.workspace().viewport_anchors());
        if !is_drag && !self.editor.input().drag().is_active() {
            self.playback.finish_gesture();
        }
        let before = self.document().revision();
        let result = run(self);
        self.editor
            .finish_pointer(before, self.playback.document().revision(), anchors);
        if let Err(error) = &result {
            self.feedback.show(format!("{error:#}"));
        }
        result
    }

    // ── Capability-scoped pointer executors ──────────────────────────────

    pub(super) fn execute_viewport_pointer(&mut self, op: pointer::ViewportOp) -> Result<Outcome> {
        let scrolling = matches!(
            op,
            pointer::ViewportOp::ScrollDeck { .. } | pointer::ViewportOp::ScrollGraph { .. }
        );
        self.run_pointer(scrolling, false, |app| {
            let outcome = app
                .editor
                .resolve_viewport_pointer(op, &app.playback, &app.assets)?;
            app.execute_viewport_outcome(outcome)
        })
    }

    pub(super) fn execute_material_pointer(&mut self, op: pointer::MaterialOp) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app.editor.resolve_material_pointer(op, &app.playback)?;
            match outcome {
                MaterialOutcome::Message(msg) => {
                    app.feedback.show(msg);
                    Ok(Outcome::default())
                }
                MaterialOutcome::LeaveFollow(label) => {
                    app.leave_follow(label);
                    Ok(Outcome::default())
                }
                MaterialOutcome::Visit(visit) => app.visit(visit),
                MaterialOutcome::Audition(req) => app.audition(req),
                MaterialOutcome::Select(edit) => app.apply_selection_edit(edit),
                MaterialOutcome::ToggleBypass(id) => {
                    app.change_bypass(BypassTarget::Node(id), SwitchIntent::Toggle)
                }
                MaterialOutcome::Dismiss => app.dismiss(),
            }
        })
    }

    pub(super) fn execute_score_pointer(&mut self, op: pointer::ScoreOp) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app
                .editor
                .resolve_score_pointer(op, app.playback.document())?;
            match outcome {
                ScoreOutcome::Done => Ok(Outcome::default()),
                ScoreOutcome::Message(msg) => {
                    app.feedback.show(msg);
                    Ok(Outcome::default())
                }
                ScoreOutcome::LeaveFollow(label) => {
                    app.leave_follow(label);
                    Ok(Outcome::default())
                }
                ScoreOutcome::Seek(step) => {
                    app.move_cursor(Cursor::Score(None, step));
                    app.execute_live(LiveOp::CueSelection {
                        play: app.playback.playing(),
                    })
                }
                ScoreOutcome::Visit(visit) => app.visit(visit),
                ScoreOutcome::Cursor(cursor) => {
                    app.move_cursor(cursor);
                    Ok(Outcome::default())
                }
                ScoreOutcome::View(view) => app.execute_view(view),
                ScoreOutcome::LoopSection(section) => {
                    app.execute_live(LiveOp::Loop(LoopChange::Section(section)))
                }
                ScoreOutcome::ToggleLaneMix { lane_id, flag } => {
                    app.change_mix(MixTarget::Lane(lane_id), flag, SwitchIntent::Toggle)
                }
                ScoreOutcome::InspectLane(lane) => app.execute_view(ViewOp::SelectLane { lane }),
                ScoreOutcome::ReplaceLaneRack(id) => {
                    let label = app
                        .editor
                        .open_replace_lane_rack(app.playback.document(), id)?;
                    app.feedback.show(label);
                    Ok(Outcome::default())
                }
                ScoreOutcome::ReplacePlacement(id) => {
                    let label =
                        app.editor
                            .open_replace(app.playback.document(), id, Replacement::Node)?;
                    app.feedback.show(label);
                    Ok(Outcome::default())
                }
                ScoreOutcome::EditSection(id) => {
                    app.execute_studio(StudioCommand::Workflow(WorkflowKind::EditSection(id)))
                }
                ScoreOutcome::QuickAddLane => app.apply_selection_edit(SelectionEdit::AddLane),
                ScoreOutcome::ScoreGesture(gesture) => app.execute_authored(gesture.into()),
                ScoreOutcome::NudgeLaneTranspose {
                    lane_id,
                    delta,
                    repeat,
                } => app.execute_authored(
                    HandGesture::Nudge {
                        address: ParamRef::Lane {
                            lane: lane_id,
                            slot: VoiceSlotParam::Transpose,
                        },
                        direction: delta,
                        coarse: false,
                        repeat,
                    }
                    .into(),
                ),
                ScoreOutcome::Select(edit) => app.apply_selection_edit(edit),
            }
        })
    }

    pub(super) fn execute_mixer_pointer(&mut self, op: pointer::MixerOp) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app
                .editor
                .resolve_mixer_pointer(op, app.playback.document())?;
            match outcome {
                MixerOutcome::Done => Ok(Outcome::default()),
                MixerOutcome::Message(msg) => {
                    app.feedback.show(msg);
                    Ok(Outcome::default())
                }
                MixerOutcome::Cursor(cursor) => {
                    app.move_cursor(cursor);
                    Ok(Outcome::default())
                }
                MixerOutcome::Visit(visit) => app.visit(visit),
                MixerOutcome::ToggleMix(rack, flag) => {
                    app.change_mix(MixTarget::Rack(rack), flag, SwitchIntent::Toggle)
                }
            }
        })
    }

    pub(super) fn execute_chain_pointer(&mut self, op: pointer::ChainOp) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app
                .editor
                .resolve_chain_pointer(op, app.playback.document())?;
            match outcome {
                ChainOutcome::Done => Ok(Outcome::default()),
                ChainOutcome::Message(msg) => {
                    app.feedback.show(msg);
                    Ok(Outcome::default())
                }
                ChainOutcome::Visit(visit) => app.visit(visit),
                ChainOutcome::ToggleBypass(target) => {
                    app.change_bypass(target, SwitchIntent::Toggle)
                }
                ChainOutcome::Author(op) => app.execute_authored(op.into()),
            }
        })
    }

    pub(super) fn execute_control_pointer(&mut self, op: pointer::ControlOp) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app
                .editor
                .resolve_control_pointer(op, &app.playback, &app.assets)?;
            match outcome {
                ControlOutcome::Cursor(cursor) => {
                    app.move_cursor(cursor);
                    Ok(Outcome::default())
                }
                ControlOutcome::Row(row, action) => app.execute_control_row(row, action),
                ControlOutcome::OpenCurrent => app.execute_open_current(),
                ControlOutcome::OpenParameter(address) => app.open_parameter_input(address),
                ControlOutcome::Author(op) => app.execute_authored(*op),
            }
        })
    }

    pub(super) fn execute_drag_pointer(&mut self, op: pointer::DragOp) -> Result<Outcome> {
        self.run_pointer(false, true, |app| {
            let outcome = app.editor.resolve_drag_pointer(
                op,
                app.playback.document(),
                &app.assets,
                app.hardware.config(),
            )?;
            match outcome {
                DragOutcome::Done => Ok(Outcome::default()),
                DragOutcome::Control(row, action) => app.execute_control_row(row, action),
                DragOutcome::MacroPosition { index, value } => {
                    let out = app.execute_authored(
                        HandGesture::Position(ParamRef::Macro { index }, value).into(),
                    )?;
                    app.move_cursor(Cursor::MacroBinding {
                        index,
                        binding: None,
                    });
                    Ok(out)
                }
                DragOutcome::Scrub { index, norm } => {
                    let radial = app.editor.scrub_petal(index, norm);
                    app.execute_radial_outcome(radial)
                }
                DragOutcome::Select(edit) => app.apply_selection_edit(edit),
                DragOutcome::Author(op) => app.execute_authored(op),
            }
        })
    }

    pub(super) fn execute_lens_pointer(&mut self, op: pointer::LensOp) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app
                .editor
                .resolve_lens_pointer(op, &app.playback, &app.assets)?;
            match outcome {
                LensOutcome::Done => Ok(Outcome::default()),
                LensOutcome::Graph(graph) => match graph {
                    GraphOutcome::Done => Ok(Outcome::default()),
                    GraphOutcome::Message(msg) => {
                        app.feedback.show(msg);
                        Ok(Outcome::default())
                    }
                    GraphOutcome::Visit(visit) => app.visit(visit),
                },
                LensOutcome::Sound(sound) => match sound {
                    SoundOutcome::Done => Ok(Outcome::default()),
                    SoundOutcome::Message(msg) => {
                        app.feedback.show(msg);
                        Ok(Outcome::default())
                    }
                    SoundOutcome::ResetPickup(label) => {
                        app.hardware.reset_midi_pickup();
                        app.set_status(label);
                        Ok(Outcome::default())
                    }
                    SoundOutcome::BrowseSamples => {
                        let target = app
                            .editor
                            .browser_target(app.document().authored_project())?;
                        app.browse_samples(target)
                    }
                    SoundOutcome::Visit(visit) => app.visit(visit),
                    SoundOutcome::ToggleBypass(target) => {
                        app.change_bypass(target, SwitchIntent::Toggle)
                    }
                    SoundOutcome::Author(op) => app.execute_authored(op.into()),
                },
                LensOutcome::Sample(sample) => app.execute_sample_outcome(sample),
            }
        })
    }

    pub(super) fn execute_performance_pointer(
        &mut self,
        op: pointer::PerformanceOp,
    ) -> Result<Outcome> {
        self.run_pointer(false, false, |app| {
            let outcome = app
                .editor
                .resolve_performance_pointer(op, app.playback.document())?;
            match outcome {
                PerformanceOutcome::Done => Ok(Outcome::default()),
                PerformanceOutcome::LeaveFollow(label) => {
                    app.leave_follow(label);
                    Ok(Outcome::default())
                }
                PerformanceOutcome::AssignMacro(index) => {
                    app.move_cursor(Cursor::Macro(index.into()));
                    app.set_status(format!(
                        "Drag to a dial or fader to assign M{}",
                        usize::from(index) + 1
                    ));
                    Ok(Outcome::default())
                }
                PerformanceOutcome::Jam(jam) => app.execute_jam_outcome(jam),
                PerformanceOutcome::LaunchPart(slot) => app.launch_part(slot),
                PerformanceOutcome::JumpSection(section) => {
                    app.execute_live(LiveOp::JumpSection { section, at: None })
                }
                PerformanceOutcome::OpenSection(id) => {
                    app.visit(Visit::Section { id, focus: true })
                }
                PerformanceOutcome::OpenNode(node) => app.execute_view(ViewOp::SelectNode { node }),
                PerformanceOutcome::Live(op) => app.execute_live(op),
                PerformanceOutcome::Cursor(cursor) => {
                    app.move_cursor(cursor);
                    Ok(Outcome::default())
                }
                PerformanceOutcome::ActivateMacro => {
                    let out = app.editor.macro_verb(
                        &app.playback,
                        &app.assets,
                        commands::TargetVerb::ActivateOrOpen,
                    )?;
                    app.execute_macro_verb(out)
                }
                PerformanceOutcome::KeepMarkedTake => app.keep_marked_take(),
                PerformanceOutcome::SaveTake => {
                    app.open_file_hub(FileHubTarget::SaveTake);
                    Ok(Outcome::default())
                }
                PerformanceOutcome::OpenDevices(tab) => app.open_device_tab(tab, true),
                PerformanceOutcome::SetDevicesTab(tab) => app.open_device_tab(tab, false),
                PerformanceOutcome::SelectDevice { row, activate } => {
                    app.select_device_row(row, activate)
                }
            }
        })
    }

    pub(super) fn execute_overlay_pointer(&mut self, op: pointer::OverlayOp) -> Result<Outcome> {
        let scrolling = matches!(
            op,
            pointer::OverlayOp::Sheet(_, pointer::SheetOp::Scroll(_))
        );
        self.run_pointer(scrolling, false, |app| {
            let outcome = app.editor.resolve_overlay_pointer(
                op,
                &app.playback,
                &app.assets,
                app.hardware.config(),
            )?;
            match outcome {
                OverlayOutcome::Done => Ok(Outcome::default()),
                OverlayOutcome::Message(msg) => {
                    app.feedback.show(msg);
                    Ok(Outcome::default())
                }
                OverlayOutcome::Dismiss => app.dismiss(),
                OverlayOutcome::OpenRadial(target, origin) => app.open_radial(target, origin),
                OverlayOutcome::SongProperties(row) => {
                    let label = app.editor.open_song_properties(
                        app.playback.document().project(),
                        row,
                        false,
                    );
                    app.set_status(label);
                    Ok(Outcome::default())
                }
                OverlayOutcome::FileHub(target) => {
                    app.open_file_hub(target);
                    Ok(Outcome::default())
                }
                OverlayOutcome::Palette => {
                    app.open_palette();
                    Ok(Outcome::default())
                }
                OverlayOutcome::Help => {
                    app.open_help(None, 0);
                    Ok(Outcome::default())
                }
                OverlayOutcome::BrowserAction(action) => {
                    let out = app.editor.browser_action(app.document(), action)?;
                    app.execute_browser_action(out)
                }
                OverlayOutcome::Card(motion) => {
                    app.editor
                        .navigate_card(app.playback.document(), &app.assets, motion);
                    Ok(Outcome::default())
                }
                OverlayOutcome::Settings(settings) => app.execute_settings(settings),
                OverlayOutcome::SongProps(sp) => app.execute_song_props(sp),
                OverlayOutcome::Choose(choose) => app.execute_choose_outcome(choose),
                OverlayOutcome::PalettePick(pick) => app.execute_palette_outcome(pick),
                OverlayOutcome::SelectSample { request, accept } => {
                    app.select_browser_sample(request, accept)
                }
                OverlayOutcome::Preview => app.preview_browser_selection(),
                OverlayOutcome::Files(nav) => app.browse_files(nav),
                OverlayOutcome::File(op) => app.file_operation(op),
                OverlayOutcome::Confirm(verb) => app.confirm(verb),
                OverlayOutcome::SubmitField => app.submit_field(),
                OverlayOutcome::Form(action) => {
                    let sheet = app.editor.form_result(&app.playback, &app.assets, action)?;
                    app.execute_sheet_outcome(sheet)
                }
                OverlayOutcome::Source => {
                    let prov = app.editor.provenance(
                        app.playback.document(),
                        commands::dialog::ProvenanceAction::Source,
                    )?;
                    app.execute_provenance(prov)
                }
                OverlayOutcome::Ring(op) => {
                    let radial = app.editor.ring_gesture(op);
                    app.execute_radial_outcome(radial)
                }
            }
        })
    }

    // ── Shared narrow outcome executors ──────────────────────────────────

    fn execute_viewport_outcome(&mut self, outcome: ViewportOutcome) -> Result<Outcome> {
        match outcome {
            ViewportOutcome::Done => Ok(Outcome::default()),
            ViewportOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            ViewportOutcome::LeaveFollow => {
                self.leave_follow(None);
                Ok(Outcome::default())
            }
            ViewportOutcome::TakeScroll(delta) => {
                self.execute_live(LiveOp::Take(TakeGesture::Scroll(delta)))
            }
            ViewportOutcome::ScrollDevices(delta) => {
                self.hardware.scroll_device_rows(delta);
                Ok(Outcome::default())
            }
        }
    }

    pub(super) fn execute_reveal_outcome(&mut self, outcome: RevealOutcome) -> Result<Outcome> {
        match outcome {
            RevealOutcome::Done => Ok(Outcome::default()),
            RevealOutcome::Cursor(cursor) => {
                self.move_cursor(cursor);
                Ok(Outcome::default())
            }
            RevealOutcome::Visit(visit) => self.visit(visit),
            RevealOutcome::TakeMove(bar) => self.execute_live(LiveOp::Take(TakeGesture::Move(bar))),
            RevealOutcome::SelectDevice(row) => self.select_device_row(row, false),
        }
    }

    pub(super) fn execute_sample_outcome(&mut self, outcome: SampleOutcome) -> Result<Outcome> {
        match outcome {
            SampleOutcome::Done => Ok(Outcome::default()),
            SampleOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            SampleOutcome::Browse(target) => self.browse_samples(target),
            SampleOutcome::Audition(req) => self.audition(req),
            SampleOutcome::SampleEdit(edit) => {
                let plan = self.durable_document().plan_sample(
                    self.editor.workspace(),
                    self.editor.input().drag(),
                    edit,
                )?;
                self.apply_edit_decision(plan)
            }
            SampleOutcome::Command(target, command) => self.sample_command(target, command),
            SampleOutcome::SampleSetting(setting) => {
                self.feedback
                    .show(self.editor.change_sample_setting(setting));
                Ok(Outcome::default())
            }
            SampleOutcome::Author(op) => self.execute_authored(*op),
            SampleOutcome::WriteMetadata(key) => {
                self.execute_session(SessionOp::WriteSampleRiffMetadata {
                    rack: key.rack_id,
                    zone: key.zone_id,
                    module: key.module_id,
                })
            }
            SampleOutcome::Prompt(input, status) => {
                Ok(self.present_prompt(value_editor::ValuePrompt { input, status }))
            }
            SampleOutcome::OpenRadial { target, origin } => self.open_menu(target, origin),
        }
    }

    pub(super) fn execute_sample_verb(&mut self, outcome: SampleVerbOutcome) -> Result<Outcome> {
        match outcome {
            SampleVerbOutcome::Done => Ok(Outcome::default()),
            SampleVerbOutcome::Sample(sample) => self.execute_sample_outcome(sample),
            SampleVerbOutcome::Input(start) => match start {
                SampleInputStart::Prompt(prompt) => Ok(self.present_prompt(prompt)),
                SampleInputStart::Browse(target) => self.browse_samples(target),
                SampleInputStart::SampleSetting(setting) => {
                    self.feedback
                        .show(self.editor.change_sample_setting(setting));
                    Ok(Outcome::default())
                }
            },
        }
    }

    pub(super) fn execute_key_route(&mut self, route: KeyRoute) -> Result<Outcome> {
        match route {
            KeyRoute::Done => Ok(Outcome::default()),
            KeyRoute::Stop => self.execute_live(LiveOp::Stop),
            KeyRoute::Chord(cmd) => self.execute_studio(cmd),
            KeyRoute::Confirm(verb) => self.confirm(verb),
            KeyRoute::Value(value) => match value {
                ValueKeyOutcome::Done => Ok(Outcome::default()),
                ValueKeyOutcome::Cancelled => {
                    if !self.document().preview_active() {
                        self.set_status("Value entry cancelled");
                    }
                    Ok(Outcome::default())
                }
                ValueKeyOutcome::Submit => self.submit_field(),
            },
            KeyRoute::Radial(radial) => self.execute_radial_outcome(radial),
            KeyRoute::Sheet(sheet) => self.execute_sheet_key(sheet),
            KeyRoute::Layer(layer) => match layer {
                LayerKeyOutcome::Done => Ok(Outcome::default()),
                LayerKeyOutcome::Message(msg) => {
                    self.feedback.show(msg);
                    Ok(Outcome::default())
                }
                LayerKeyOutcome::LaunchPart(slot) => self.launch_part(slot),
                LayerKeyOutcome::ToggleLane(lane) => {
                    self.execute_live(LiveOp::ToggleLane { lane, at: None })
                }
            },
            KeyRoute::Live(live) => match live {
                LiveKeyOutcome::Done => Ok(Outcome::default()),
                LiveKeyOutcome::Message(msg) => {
                    self.feedback.show(msg);
                    Ok(Outcome::default())
                }
                LiveKeyOutcome::JumpSection(section) => {
                    self.execute_live(LiveOp::JumpSection { section, at: None })
                }
                LiveKeyOutcome::ClearLaneFlag(flag) => {
                    let update = self.playback.clear_every_lane_flag(flag)?;
                    Ok(self.report_live(update))
                }
                LiveKeyOutcome::ToggleMix(target, flag) => {
                    self.change_mix(target, flag, SwitchIntent::Toggle)
                }
                LiveKeyOutcome::Live(op) => self.execute_live(op),
                LiveKeyOutcome::KeepOverride(lane) => {
                    self.execute_authored(ParamOp::KeepOverride { lane }.into())
                }
                LiveKeyOutcome::KeepMarkedTake => self.keep_marked_take(),
                LiveKeyOutcome::ReviewStage => self.review_stage(),
            },
            KeyRoute::Jam(jam) => self.execute_jam_outcome(jam),
            KeyRoute::Cancel(cancel) => match cancel {
                CancelOutcome::CancelLearn => self.midi_learn(None),
                CancelOutcome::DiscardStage => self.execute_live(LiveOp::FinishStaging {
                    choice: StageChoice::Discard,
                }),
                CancelOutcome::ClearTake => self.execute_live(LiveOp::Take(TakeGesture::Clear)),
                CancelOutcome::Message(msg) => {
                    self.set_status(msg);
                    Ok(Outcome::default())
                }
                CancelOutcome::Back => self.reframe(WorkspaceOp::Back),
            },
            KeyRoute::Bloom(bloom) => match bloom {
                BloomOutcome::Message(msg) => {
                    self.feedback.show(msg);
                    Ok(Outcome::default())
                }
                BloomOutcome::Select(edit) => self.apply_selection_edit(edit),
            },
            KeyRoute::Studio(studio) => match studio {
                StudioKeyOutcome::Done => Ok(Outcome::default()),
                StudioKeyOutcome::Studio(cmd) => self.execute_studio(cmd),
                StudioKeyOutcome::NextTile(forward) => self.reframe(WorkspaceOp::NextTile(forward)),
                StudioKeyOutcome::ZoomFit => {
                    self.zoom_focused(workspace::Zoom::Fit);
                    Ok(Outcome::default())
                }
                StudioKeyOutcome::CancelLearn => self.midi_learn(None),
                StudioKeyOutcome::Unlearn => self.unlearn_midi_target(),
                StudioKeyOutcome::Target(verb, modifiers) => {
                    if !self.reveal_target()? {
                        return Ok(Outcome::default());
                    }
                    if self
                        .editor
                        .workspace()
                        .focused_canvas()
                        .is_some_and(|c| verb.suspends_follow(c))
                    {
                        self.interrupt_follow();
                    }
                    self.execute_target_verb(verb, modifiers)
                }
                StudioKeyOutcome::RadialTarget => self.open_radial_target(),
                StudioKeyOutcome::Radial(target, origin) => self.open_radial(target, origin),
                StudioKeyOutcome::Select(edit) => self.apply_selection_edit(edit),
                StudioKeyOutcome::Back => match self.playback.try_cancel_pending(false)? {
                    Some(update) => Ok(self.report_live(update)),
                    None => self.reframe(WorkspaceOp::Back),
                },
            },
        }
    }

    fn execute_sheet_key(&mut self, sheet: SheetKeyOutcome) -> Result<Outcome> {
        match sheet {
            SheetKeyOutcome::Done => Ok(Outcome::default()),
            SheetKeyOutcome::Dismiss => self.dismiss(),
            SheetKeyOutcome::Message(msg) => {
                self.set_status(msg);
                Ok(Outcome::default())
            }
            SheetKeyOutcome::Form(outcome) => self.execute_sheet_outcome(outcome),
            SheetKeyOutcome::SampleBrowser(sb) => match sb {
                SampleBrowserKeyOutcome::Done => Ok(Outcome::default()),
                SampleBrowserKeyOutcome::PlayOrStopPreview => self.play_or_stop_preview(),
                SampleBrowserKeyOutcome::Load => {
                    let out = self
                        .editor
                        .browser_action(self.document(), BrowserAction::Load)?;
                    self.execute_browser_action(out)
                }
                SampleBrowserKeyOutcome::Dismiss => self.dismiss(),
                SampleBrowserKeyOutcome::SampleIntent(intent) => self.sample_intent(intent),
                SampleBrowserKeyOutcome::SelectSample { request, accept } => {
                    self.select_browser_sample(request, accept)
                }
            },
            SheetKeyOutcome::PresetBrowser(pb) => match pb {
                PresetKeyOutcome::Done => Ok(Outcome::default()),
                PresetKeyOutcome::Message(msg) => {
                    self.feedback.show(msg);
                    Ok(Outcome::default())
                }
                PresetKeyOutcome::Preview => self.preview_browser_selection(),
                PresetKeyOutcome::PlayOrStopPreview => self.play_or_stop_preview(),
                PresetKeyOutcome::Action(action) => {
                    let out = self.editor.browser_action(self.document(), action)?;
                    self.execute_browser_action(out)
                }
                PresetKeyOutcome::Dismiss => self.dismiss(),
                PresetKeyOutcome::ReloadPresets => self.execute_session(SessionOp::ReloadPresets),
            },
            SheetKeyOutcome::GrooveBrowser(gb) => match gb {
                GrooveKeyOutcome::Done => Ok(Outcome::default()),
                GrooveKeyOutcome::Message(msg) => {
                    self.feedback.show(msg);
                    Ok(Outcome::default())
                }
                GrooveKeyOutcome::Preview => self.preview_browser_selection(),
                GrooveKeyOutcome::PlayOrStopPreview => self.play_or_stop_preview(),
                GrooveKeyOutcome::Action(action) => {
                    let out = self.editor.browser_action(self.document(), action)?;
                    self.execute_browser_action(out)
                }
                GrooveKeyOutcome::Dismiss => self.dismiss(),
                GrooveKeyOutcome::LoadGrooveBank => {
                    self.open_file_hub(FileHubTarget::LoadGrooveBank);
                    Ok(Outcome::default())
                }
            },
            SheetKeyOutcome::SongProps(sp) => self.execute_song_props(sp),
            SheetKeyOutcome::Palette(pick) => self.execute_palette_outcome(pick),
            SheetKeyOutcome::FileHub(fh) => self.execute_file_hub_outcome(fh),
            SheetKeyOutcome::Picker(pk) => match pk {
                PickerKeyOutcome::Done => Ok(Outcome::default()),
                PickerKeyOutcome::Message(msg) => {
                    self.feedback.show(msg);
                    Ok(Outcome::default())
                }
                PickerKeyOutcome::Cancelled(message) => {
                    let out = if self.playback.is_any_auditioning() {
                        self.stop_audition()?
                    } else {
                        Outcome::default()
                    };
                    self.set_status(message);
                    Ok(out)
                }
                PickerKeyOutcome::Picked(choice) => self.activate_picked(*choice),
                PickerKeyOutcome::PlayOrStopPreview => self.play_or_stop_preview(),
                PickerKeyOutcome::Audition(req) => self.audition(req),
            },
            SheetKeyOutcome::Provenance(prov) => self.execute_provenance(prov),
            SheetKeyOutcome::Help(action) => match action {
                state::HelpAction::Handled => Ok(Outcome::default()),
                state::HelpAction::ToggleTransport => self.play_or_stop_preview(),
            },
            SheetKeyOutcome::Settings(settings) => self.execute_settings(settings),
            SheetKeyOutcome::Inspect(inspect) => match inspect {
                InspectKeyOutcome::Done => Ok(Outcome::default()),
                InspectKeyOutcome::Card(motion) => {
                    self.editor
                        .navigate_card(self.playback.document(), &self.assets, motion);
                    Ok(Outcome::default())
                }
                InspectKeyOutcome::ReloadSamples => self.execute_session(SessionOp::ReloadSamples),
            },
        }
    }

    pub(super) fn execute_value_submission(&mut self, sub: ValueSubmission) -> Result<Outcome> {
        match sub {
            ValueSubmission::Done => Ok(Outcome::default()),
            ValueSubmission::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            ValueSubmission::Hand(gesture) => self.execute_authored(gesture.into()),
            ValueSubmission::ScoreGesture(gesture) => self.execute_authored(gesture.into()),
            ValueSubmission::Select(edit) => self.apply_selection_edit(edit),
            ValueSubmission::ZoneEdit(rack, zone, change) => {
                self.edit_zone(Some(rack), Some(zone), change)
            }
            ValueSubmission::CueBar { bar } => self.execute_live(LiveOp::CueBar { bar }),
            ValueSubmission::LatencyTrim(ms) => {
                self.request_device(preferences::InputEdit::Latency(ms).into())
            }
            ValueSubmission::Author(op) => self.execute_authored(op),
            ValueSubmission::Setting(change) => self.change_preference(change),
            ValueSubmission::ExportGroove(plan) => {
                self.publish_groove(document::GrooveRequest::Submit(Arc::new(plan)))
            }
            ValueSubmission::SampleSeek { frame, frames } => {
                self.editor.seek_sample(frame, frames);
                Ok(Outcome::default())
            }
            ValueSubmission::SampleSetting(setting) => {
                self.feedback
                    .show(self.editor.change_sample_setting(setting));
                Ok(Outcome::default())
            }
        }
    }

    pub(super) fn execute_sheet_outcome(&mut self, outcome: SheetOutcome) -> Result<Outcome> {
        match outcome {
            SheetOutcome::Done => Ok(Outcome::default()),
            SheetOutcome::Dismiss => self.dismiss(),
            SheetOutcome::PresentSheet(sheet) => self.present_sheet(sheet),
            SheetOutcome::SubmitSheet(submission) => match self.submit_sheet(*submission) {
                Ok(outcome) => Ok(outcome),
                Err(error) => {
                    let message = format!("{error:#}");
                    self.editor.sheet_outcome(Some(&message));
                    self.feedback.show(message);
                    Ok(Outcome::default())
                }
            },
            SheetOutcome::BrowseSample(target) => self.browse_samples(target),
            SheetOutcome::ChooseFolder => self.issue_dialog(file_hub::DialogTarget::Workflow),
            SheetOutcome::Audition(req) => self.audition(req),
        }
    }

    pub(super) fn execute_dialog_outcome(&mut self, outcome: DialogOutcome) -> Result<Outcome> {
        match outcome {
            DialogOutcome::Cancelled => {
                self.set_status("File dialog cancelled");
                Ok(Outcome::default())
            }
            DialogOutcome::File(op) => self.file_operation(op),
            DialogOutcome::SaveBundle(dir) => self.execute_session(SessionOp::SaveBundle { dir }),
            DialogOutcome::Setting(change) => self.change_preference(change),
            DialogOutcome::SampleFolder(path) => {
                self.feedback
                    .show(self.editor.apply_workflow_sample_folder(path)?);
                Ok(Outcome::default())
            }
        }
    }

    fn execute_file_hub_outcome(&mut self, outcome: file_hub::Outcome) -> Result<Outcome> {
        match outcome {
            file_hub::Outcome::Done => Ok(Outcome::default()),
            file_hub::Outcome::Dismiss => self.dismiss(),
            file_hub::Outcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            file_hub::Outcome::PlayOrStopPreview => self.play_or_stop_preview(),
            file_hub::Outcome::Navigate(nav) => self.browse_files(nav),
            file_hub::Outcome::File(op) => self.file_operation(op),
            file_hub::Outcome::NewProject => self.request_new_project(),
            file_hub::Outcome::SaveBundle(dir) => {
                self.execute_session(SessionOp::SaveBundle { dir })
            }
            file_hub::Outcome::LoadTake(path) => self.execute_session(SessionOp::LoadTake { path }),
        }
    }

    fn browse_files(&mut self, change: file_hub::Navigation) -> Result<Outcome> {
        let mut out = if matches!(change, file_hub::Navigation::Reload) {
            self.reload_presets()?
        } else {
            Outcome::default()
        };
        let sources = file_hub::Listing {
            io: self.io.as_ref(),
            doc: self.playback.document(),
            config: self.hardware.config(),
            assets: &self.assets,
        };
        let next = self.editor.browse_files(&sources, change)?;
        out.merge(self.execute_file_hub_outcome(next)?);
        Ok(out)
    }

    fn execute_radial_outcome(&mut self, outcome: RadialOutcome) -> Result<Outcome> {
        match outcome {
            RadialOutcome::Done => Ok(Outcome::default()),
            RadialOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            RadialOutcome::Dismiss => self.dismiss(),
            RadialOutcome::FireStage => self.execute_live(LiveOp::FinishStaging {
                choice: StageChoice::Fire,
            }),
            RadialOutcome::BindRing(address, label) => {
                let child = self
                    .commands()
                    .menu()
                    .build_param_bind_ring(address, &label);
                if let Some(prompt) = self.editor.enter_binding_ring(child) {
                    self.feedback.show_radial(prompt);
                }
                Ok(Outcome::default())
            }
            RadialOutcome::Petal(command) => {
                if !command.retain_menu() {
                    self.dismiss()?;
                }
                self.execute_radial(command)
            }
            RadialOutcome::OpenParameter(address) => self.open_parameter_input(address),
            RadialOutcome::NoteEntry(node, step, field) => {
                let prompt = self
                    .fields()
                    .begin_note_sculpt_value_input(node, step, field)?;
                Ok(self.present_prompt(prompt))
            }
            RadialOutcome::Hand(gesture) => self.execute_authored(gesture.into()),
            RadialOutcome::Select(edit) => self.apply_selection_edit(edit),
        }
    }

    fn execute_choose_outcome(&mut self, outcome: ChooseOutcome) -> Result<Outcome> {
        match outcome {
            ChooseOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            ChooseOutcome::Picked(choice) => self.activate_picked(*choice),
        }
    }

    fn activate_picked(&mut self, choice: picker::Pick) -> Result<Outcome> {
        let mut out = if self.playback.is_any_auditioning() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        let picked = self
            .editor
            .activate_pick(&self.playback, &self.assets, choice)?;
        out.merge(self.execute_pick_outcome(picked)?);
        Ok(out)
    }

    fn execute_pick_outcome(&mut self, outcome: PickOutcome) -> Result<Outcome> {
        match outcome {
            PickOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            PickOutcome::Author(op) => self.execute_authored(op),
            PickOutcome::Workflow(kind) => {
                let sheet = self
                    .editor
                    .begin_workflow(&self.playback, &self.assets, kind)?;
                self.present_sheet(sheet)
            }
            PickOutcome::FileHub(target) => {
                self.open_file_hub(target);
                Ok(Outcome::default())
            }
            PickOutcome::Device(choice) => self.request_device(choice),
            PickOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
            PickOutcome::OpenParameter(address) => self.open_parameter_input(address),
            PickOutcome::PresentSheet(sheet) => self.present_sheet(sheet),
            PickOutcome::Select(edit) => self.apply_selection_edit(edit),
            PickOutcome::Link(link) => self.execute_link_choose(link),
            PickOutcome::GraphCable(cable) => self.execute_graph_cable(cable),
            PickOutcome::ZoneAddition(rack, change) => self.add_zone(Some(rack), change),
            PickOutcome::ZoneEdit(rack, zone, change) => {
                self.edit_zone(Some(rack), Some(zone), change)
            }
            PickOutcome::Browse(target) => self.browse_samples(target),
            PickOutcome::Visit(visit) => self.visit(visit),
        }
    }

    fn execute_graph_cable(&mut self, outcome: GraphCableOutcome) -> Result<Outcome> {
        match outcome {
            GraphCableOutcome::PresentSheet(sheet) => self.present_sheet(sheet),
            GraphCableOutcome::OpenMacro { index, binding } => self.visit(Visit::Macro {
                index,
                binding: Some(binding),
            }),
            GraphCableOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            GraphCableOutcome::Visit(visit) => self.visit(visit),
        }
    }

    fn execute_link_choose(&mut self, outcome: LinkChooseOutcome) -> Result<Outcome> {
        match outcome {
            LinkChooseOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            LinkChooseOutcome::Offer(picker) => {
                let label = self.editor.open_picker(*picker);
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            LinkChooseOutcome::PresentSheet(sheet) => self.present_sheet(sheet),
            LinkChooseOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
            LinkChooseOutcome::Follow(follow) => self.execute_follow_param(follow),
            LinkChooseOutcome::OpenMacro { index, binding } => {
                self.visit(Visit::Macro { index, binding })
            }
            LinkChooseOutcome::OpenNode(node) => self.execute_view(ViewOp::SelectNode { node }),
            LinkChooseOutcome::OpenEffect(device) => {
                self.execute_view(ViewOp::SelectEffect { device })
            }
            LinkChooseOutcome::SongProperties(row) => {
                let label = self.editor.open_song_properties(
                    self.playback.document().project(),
                    row,
                    false,
                );
                self.set_status(label);
                Ok(Outcome::default())
            }
            LinkChooseOutcome::EditSection(id) => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditSection(id)))
            }
            LinkChooseOutcome::EditModulation(id) => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditModulation(id)))
            }
            LinkChooseOutcome::Author(op) => self.execute_authored(op),
            LinkChooseOutcome::ToggleBypass(target) => {
                self.change_bypass(target, SwitchIntent::Toggle)
            }
            LinkChooseOutcome::Select(edit) => self.apply_selection_edit(edit),
        }
    }

    fn execute_follow_param(&mut self, follow: ParamFollow) -> Result<Outcome> {
        match follow {
            ParamFollow::SongProperties(row) => {
                let label = self.editor.open_song_properties(
                    self.playback.document().project(),
                    row,
                    false,
                );
                self.set_status(label);
                Ok(Outcome::default())
            }
            ParamFollow::EditSection(id) => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditSection(id)))
            }
            ParamFollow::OpenSection(id) => self.visit(Visit::Section { id, focus: true }),
            ParamFollow::OpenMacro { index, binding } => {
                self.visit(Visit::Macro { index, binding })
            }
            ParamFollow::OpenNode(node) => self.execute_view(ViewOp::SelectNode { node }),
            ParamFollow::InspectLane(lane) => self.execute_view(ViewOp::SelectLane { lane }),
            ParamFollow::OpenPlacement(placement) => {
                self.execute_view(ViewOp::SelectPlacement { placement })
            }
            ParamFollow::ControlVisit(visit, target) => {
                let out = self.visit(visit)?;
                self.editor.reveal_parameter(
                    self.playback.document(),
                    Parameters::for_edit(
                        &self.playback,
                        &self.assets,
                        self.editor.workspace().arrange().step,
                    ),
                    target,
                );
                Ok(out)
            }
        }
    }

    pub(super) fn execute_control_row(&mut self, row: usize, action: RowAction) -> Result<Outcome> {
        let parameters = Parameters::for_edit(
            &self.playback,
            &self.assets,
            self.editor.workspace().arrange().step,
        );
        match self
            .editor
            .control_row(self.playback.document(), parameters, row, action)?
        {
            ControlRowOutcome::Done => Ok(Outcome::default()),
            ControlRowOutcome::OpenCurrent => self.execute_open_current(),
            ControlRowOutcome::StepDiscrete { address, delta } => {
                self.execute_authored(HandGesture::StepDiscrete { address, delta }.into())
            }
            ControlRowOutcome::Adjust(adj) => self.execute_control_adjust(adj),
        }
    }

    fn execute_control_adjust(&mut self, outcome: ControlAdjustOutcome) -> Result<Outcome> {
        match outcome {
            ControlAdjustOutcome::Done => Ok(Outcome::default()),
            ControlAdjustOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            ControlAdjustOutcome::Hand(gesture) => self.execute_authored(gesture.into()),
            ControlAdjustOutcome::Author(op) => self.execute_authored(*op),
            ControlAdjustOutcome::Live(op) => self.execute_live(op),
            ControlAdjustOutcome::ToggleBypass(target) => {
                self.change_bypass(target, SwitchIntent::Toggle)
            }
            ControlAdjustOutcome::ToggleMix(target, flag) => {
                self.change_mix(target, flag, SwitchIntent::Toggle)
            }
            ControlAdjustOutcome::ZoneEdit(rack, zone, change) => {
                self.edit_zone(Some(rack), Some(zone), change)
            }
            ControlAdjustOutcome::Select(edit) => self.apply_selection_edit(edit),
        }
    }

    fn execute_control_open(&mut self, outcome: ControlOpenOutcome) -> Result<Outcome> {
        match outcome {
            ControlOpenOutcome::Done => Ok(Outcome::default()),
            ControlOpenOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            ControlOpenOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
            ControlOpenOutcome::OpenParameter(address) => self.open_parameter_input(address),
            ControlOpenOutcome::Browse(target) => self.browse_samples(target),
            ControlOpenOutcome::Adjust(adj) => self.execute_control_adjust(adj),
            ControlOpenOutcome::OpenNode(node) => self.execute_view(ViewOp::SelectNode { node }),
            ControlOpenOutcome::OpenMacro { index, binding } => self.visit(Visit::Macro {
                index,
                binding: Some(binding),
            }),
            ControlOpenOutcome::OpenEffect(device) => {
                self.execute_view(ViewOp::SelectEffect { device })
            }
            ControlOpenOutcome::EditDuck(id) => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditDuck(id)))
            }
            ControlOpenOutcome::BrowseFilterGrooves(device) => self.browse_grooves(Some(device)),
            ControlOpenOutcome::RenameZone { rack, zone } => {
                self.execute_studio(StudioCommand::RenameEntity(EntityRef::Zone { rack, zone }))
            }
        }
    }

    pub(super) fn execute_navigate(&mut self, outcome: NavigateOutcome) -> Result<Outcome> {
        match outcome {
            NavigateOutcome::Done => Ok(Outcome::default()),
            NavigateOutcome::LeaveFollow => {
                self.leave_follow(None);
                Ok(Outcome::default())
            }
            NavigateOutcome::Cursor(cursor) => {
                self.move_cursor(cursor);
                Ok(Outcome::default())
            }
            NavigateOutcome::SelectDevice(row) => self.select_device_row(row, false),
            NavigateOutcome::TakeMove(bar) => {
                self.execute_live(LiveOp::Take(TakeGesture::Move(bar)))
            }
        }
    }

    pub(super) fn execute_open_current(&mut self) -> Result<Outcome> {
        match self.editor.open_current(&self.playback, &self.assets)? {
            OpenCurrentOutcome::Done => Ok(Outcome::default()),
            OpenCurrentOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            OpenCurrentOutcome::ReleaseNotes => Ok(self.hardware.release_held()),
            OpenCurrentOutcome::OpenNode(node) => self.execute_view(ViewOp::SelectNode { node }),
            OpenCurrentOutcome::OpenPlacement(placement) => {
                self.execute_view(ViewOp::SelectPlacement { placement })
            }
            OpenCurrentOutcome::OpenEffect(device) => {
                self.execute_view(ViewOp::SelectEffect { device })
            }
            OpenCurrentOutcome::OpenParameter(address) => self.open_parameter_input(address),
            OpenCurrentOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
            OpenCurrentOutcome::Audition(req) => self.audition(req),
            OpenCurrentOutcome::Select(edit) => self.apply_selection_edit(edit),
            OpenCurrentOutcome::ControlOpen(open) => self.execute_control_open(open),
        }
    }

    pub(super) fn execute_browser_action(
        &mut self,
        outcome: BrowserActionOutcome,
    ) -> Result<Outcome> {
        match outcome {
            BrowserActionOutcome::Done => Ok(Outcome::default()),
            BrowserActionOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            BrowserActionOutcome::KeepTrial(label) => {
                let out = self.cancel_active_preview_browser()?;
                self.feedback.show(label);
                Ok(out)
            }
            BrowserActionOutcome::InstallPreset(rack, preset) => self.install_preset(rack, *preset),
            BrowserActionOutcome::Select(edit) => self.apply_selection_edit(edit),
            BrowserActionOutcome::SampleIntent(intent) => self.sample_intent(intent),
            BrowserActionOutcome::Audition(req) => self.audition(req),
            BrowserActionOutcome::SavePreset(rack) => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::SavePreset(rack)))
            }
            BrowserActionOutcome::SaveGroove(device) => {
                let prompt = self.durable_document().prepare_groove_export(device)?;
                let value = self.fields().begin_save_filter_groove_input(
                    prompt.save,
                    prompt.current,
                    prompt.initial,
                )?;
                let mut out = self.cancel_active_preview_browser()?;
                out.merge(self.present_prompt(value));
                Ok(out)
            }
        }
    }

    pub(super) fn execute_device_verb(&mut self, outcome: DeviceVerbOutcome) -> Result<Outcome> {
        match outcome {
            DeviceVerbOutcome::Done => Ok(Outcome::default()),
            DeviceVerbOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            DeviceVerbOutcome::Device(choice) => self.request_device(choice),
            DeviceVerbOutcome::Learn => self.midi_learn(None),
            DeviceVerbOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
            DeviceVerbOutcome::Hardware(op) => self.execute_hardware(op),
            DeviceVerbOutcome::AudioPanic => self.execute_live(LiveOp::AudioPanic),
        }
    }

    pub(super) fn execute_bank_verb(&mut self, outcome: BankVerbOutcome) -> Result<Outcome> {
        match outcome {
            BankVerbOutcome::Done => Ok(Outcome::default()),
            BankVerbOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            BankVerbOutcome::Select(edit) => self.apply_selection_edit(edit),
            BankVerbOutcome::Live(op) => self.execute_live(op),
            BankVerbOutcome::ToggleLaneMix(lane, flag) => {
                self.change_mix(MixTarget::Lane(lane), flag, SwitchIntent::Toggle)
            }
            BankVerbOutcome::DropLaunchable { lane, node } => {
                self.execute_authored(ScoreEdit::DropLaunchable { lane, node }.into())
            }
            BankVerbOutcome::Audition(req) => self.audition(req),
            BankVerbOutcome::EditLaunchable { lane, node } => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::EditLaunchable {
                    lane,
                    node,
                }))
            }
        }
    }

    pub(super) fn execute_graph_verb(&mut self, outcome: GraphVerbOutcome) -> Result<Outcome> {
        match outcome {
            GraphVerbOutcome::Done => Ok(Outcome::default()),
            GraphVerbOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            GraphVerbOutcome::FocusTarget(target) => {
                self.execute_studio(StudioCommand::from(target))
            }
            GraphVerbOutcome::Author(op) => self.execute_authored(op),
            GraphVerbOutcome::PresentSheet(sheet) => self.present_sheet(sheet),
            GraphVerbOutcome::RenameLane(id) => {
                self.execute_studio(StudioCommand::RenameEntity(EntityRef::Lane(id)))
            }
            GraphVerbOutcome::Select(edit) => self.apply_selection_edit(edit),
            GraphVerbOutcome::EditCable(cable) => self.execute_graph_cable(cable),
        }
    }

    pub(super) fn execute_macro_verb(&mut self, outcome: MacroVerbOutcome) -> Result<Outcome> {
        match outcome {
            MacroVerbOutcome::Done => Ok(Outcome::default()),
            MacroVerbOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            MacroVerbOutcome::RenameMacro(index) => {
                self.execute_studio(StudioCommand::RenameEntity(EntityRef::Macro(index)))
            }
            MacroVerbOutcome::OpenParameter(address) => self.open_parameter_input(address),
            MacroVerbOutcome::Follow(follow) => self.execute_follow_param(follow),
            MacroVerbOutcome::Author(op) => self.execute_authored(op.into()),
            MacroVerbOutcome::ClearLiveValue(target) => self.execute_live(LiveOp::LiveValue {
                target,
                value: None,
            }),
        }
    }

    pub(super) fn execute_patch_outcome(&mut self, outcome: PatchOutcome) -> Result<Outcome> {
        match outcome {
            PatchOutcome::Done => Ok(Outcome::default()),
            PatchOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            PatchOutcome::OpenParameter(address) => self.open_parameter_input(address),
            PatchOutcome::Author(op) => self.execute_authored(op.into()),
            PatchOutcome::Reset(address) => {
                self.execute_authored(HandGesture::Reset(address).into())
            }
        }
    }

    fn execute_song_props(&mut self, outcome: SongPropsOutcome) -> Result<Outcome> {
        match outcome {
            SongPropsOutcome::Done => Ok(Outcome::default()),
            SongPropsOutcome::Dismiss => self.dismiss(),
            SongPropsOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            SongPropsOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
            SongPropsOutcome::OpenParameter(address) => self.open_parameter_input(address),
            SongPropsOutcome::OpenCyclePicker => {
                let label = self
                    .editor
                    .open_cycle_boundary_picker(self.playback.document())?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            SongPropsOutcome::Hand(gesture) => self.execute_authored(gesture.into()),
            SongPropsOutcome::ScoreEdit(edit) => self.execute_authored(edit.into()),
            SongPropsOutcome::Select(edit) => self.apply_selection_edit(edit),
            SongPropsOutcome::Timing(change) => self.apply_timing(change),
        }
    }

    fn execute_settings(&mut self, outcome: SettingsOutcome) -> Result<Outcome> {
        match outcome {
            SettingsOutcome::Done => Ok(Outcome::default()),
            SettingsOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            SettingsOutcome::Setting(change) => self.change_preference(change),
            SettingsOutcome::PickFolder(kind) => {
                self.issue_dialog(file_hub::DialogTarget::Settings(kind))
            }
            SettingsOutcome::ResetConfig => {
                self.activate_config(self.hardware.reset_preferences())?;
                self.reload_sample_library_from_config();
                self.feedback.show("Settings reset to defaults".into());
                if let Some(key) = self.commands().shortcut_hint(StudioCommand::SaveConfig) {
                    self.feedback.append(&format!(" · {key} saves config.json"));
                }
                Ok(Outcome::default())
            }
            SettingsOutcome::CyclePicker => {
                let label = self
                    .editor
                    .open_cycle_boundary_picker(self.playback.document())?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            SettingsOutcome::Prompt(prompt) => Ok(self.present_prompt(prompt)),
        }
    }

    fn execute_palette_outcome(&mut self, outcome: PaletteOutcome) -> Result<Outcome> {
        match outcome {
            PaletteOutcome::Done => Ok(Outcome::default()),
            PaletteOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            PaletteOutcome::Run(command) => self.execute_studio(command),
        }
    }

    fn execute_provenance(&mut self, outcome: ProvenanceOutcome) -> Result<Outcome> {
        match outcome {
            ProvenanceOutcome::Done => Ok(Outcome::default()),
            ProvenanceOutcome::Visit(visit) => self.visit(visit),
            ProvenanceOutcome::PlayOrStopPreview => self.play_or_stop_preview(),
        }
    }

    fn execute_jam_outcome(&mut self, outcome: JamOutcome) -> Result<Outcome> {
        match outcome {
            JamOutcome::Done => Ok(Outcome::default()),
            JamOutcome::Message(msg) => {
                self.feedback.show(msg);
                Ok(Outcome::default())
            }
            JamOutcome::Leave => self.change_performance_mode(false),
            JamOutcome::PlayOrStopPreview => self.play_or_stop_preview(),
            JamOutcome::Live(op) => self.execute_live(op),
            JamOutcome::FireStage => {
                let update = self
                    .playback
                    .fire_from_jam(self.editor.workspace().arrange().step)?;
                Ok(update.map(|u| self.report_live(u)).unwrap_or_default())
            }
            JamOutcome::JumpSection(section) => {
                self.execute_live(LiveOp::JumpSection { section, at: None })
            }
            JamOutcome::OpenPalette => {
                self.open_palette();
                Ok(Outcome::default())
            }
            JamOutcome::OpenHelp => {
                self.open_help(None, 0);
                Ok(Outcome::default())
            }
            JamOutcome::Note {
                key,
                midi,
                velocity,
                sustain,
            } => {
                let project = self.document().project();
                let Some(attack) = self.editor.jam_attack(project, midi, velocity, sustain)? else {
                    return self.audition(AuditionRequest::JamNote { midi, velocity });
                };
                self.assets.rack_samples_ready(project, attack.rack_id)?;
                Ok(self.hardware.play_jam_key(key, attack))
            }
        }
    }

    // ── Small shared App capability helpers ──────────────────────────────

    pub(super) fn leave_follow(&mut self, label: Option<String>) {
        self.finish_selection(workspace::CursorEffect::LeaveFollow);
        if let Some(label) = label {
            self.feedback.show(label);
        }
    }

    pub(super) fn present_prompt(&mut self, prompt: ValuePrompt) -> Outcome {
        if self
            .editor
            .present_value(prompt.input, self.playback.document().authored_project())
        {
            self.interrupt_follow();
        }
        if !self.document().preview_active() {
            self.feedback.show(prompt.status);
        }
        self.hardware.release_held()
    }

    pub(super) fn present_sheet(&mut self, sheet: Box<PropertySheet>) -> Result<Outcome> {
        let mut out = self.cancel_active_preview_browser()?;
        self.feedback.show(self.editor.show_properties(sheet));
        out.merge(self.hardware.release_held());
        Ok(out)
    }

    pub(super) fn open_parameter_input(&mut self, address: ParamRef) -> Result<Outcome> {
        let prompt = self
            .fields()
            .begin_param_value_input(address, String::new())?;
        Ok(self.present_prompt(prompt))
    }

    pub(super) fn apply_selection_edit(&mut self, edit: SelectionEdit) -> Result<Outcome> {
        let plan = self.selection_plan().plan(edit)?;
        self.apply_edit_decision(plan)
    }

    pub(super) fn apply_timing(&mut self, change: TimingChange) -> Result<Outcome> {
        let plan = change.plan(self.document().authored_project())?;
        self.publish_optional(plan)
    }

    pub(super) fn apply_switch(&mut self, action: SwitchAction) -> Result<Outcome> {
        match action {
            SwitchAction::ToggleMix(target, flag) => {
                self.change_mix(target, flag, SwitchIntent::Toggle)
            }
            SwitchAction::ToggleBypass(target) => self.change_bypass(target, SwitchIntent::Toggle),
        }
    }

    pub(super) fn open_radial(
        &mut self,
        target: RadialTarget,
        origin: RadialOrigin,
    ) -> Result<Outcome> {
        if target == RadialTarget::Leader(RadialLeader::Lens) {
            if let Some(tile) = self
                .editor
                .workspace()
                .hovered_context()
                .and_then(|h| h.tile)
            {
                self.reframe(WorkspaceOp::FocusTile(tile))?;
            }
        }
        let (menu, prompt) = self.commands().menu().start(target, origin);
        self.editor.show_radial(menu);
        self.feedback.show_radial(prompt);
        Ok(Outcome::default())
    }

    pub(super) fn open_radial_target(&mut self) -> Result<Outcome> {
        let (target, origin) = self.commands().menu().radial_target_from_hover_or_focus();
        if !self.reveal_target()? {
            return Ok(Outcome::default());
        }
        self.open_radial(target, origin)
    }

    pub(super) fn open_palette(&mut self) {
        let palette = self.commands().palette();
        self.editor.open_palette(palette);
        self.feedback.clear();
    }

    pub(super) fn open_help(&mut self, tab: Option<HelpTab>, scroll: usize) {
        let entries = self.commands().studio_shortcuts().help_entries();
        let label = self.editor.open_help_overlay(entries, tab, scroll);
        self.set_status(label);
    }

    pub(super) fn open_file_hub(&mut self, target: FileHubTarget) {
        let (hub, label) = target.prepare(&self.file_defaults());
        self.editor.open_file_hub(hub);
        self.feedback.show(label);
    }

    pub(super) fn open_device_tab(&mut self, tab: DevicesTab, open: bool) -> Result<Outcome> {
        if open {
            self.reframe(WorkspaceOp::OpenDeck(DeckKind::Midi))?;
        }
        self.feedback.show(self.hardware.show_device_tab(tab));
        self.move_cursor(Cursor::Control(0));
        Ok(Outcome::default())
    }

    pub(super) fn select_device_row(
        &mut self,
        row: devices::Row,
        activate: bool,
    ) -> Result<Outcome> {
        if self.hardware.select_device_row(row).is_some() && activate {
            let out = self.editor.device_verb(
                &self.playback,
                &self.assets,
                &self.hardware,
                commands::TargetVerb::ActivateOrOpen,
            )?;
            return self.execute_device_verb(out);
        }
        Ok(Outcome::default())
    }

    pub(super) fn zoom_focused(&mut self, zoom: workspace::Zoom) {
        if let Some(message) = self.editor.zoom_focused(&self.playback, &self.assets, zoom) {
            self.feedback.show(message);
        }
    }

    pub(super) fn execute_playback_toggle(
        &mut self,
        target: preview::PlaybackToggle,
    ) -> Result<Outcome> {
        match target {
            preview::PlaybackToggle::Play => self.execute_live(LiveOp::Play { playing: true }),
            preview::PlaybackToggle::Pause => self.execute_live(LiveOp::Play { playing: false }),
            preview::PlaybackToggle::StopPreview => self.audition(AuditionRequest::EndPreview),
        }
    }

    pub(super) fn play_or_stop_preview(&mut self) -> Result<Outcome> {
        self.execute_playback_toggle(self.playback.playback_toggle())
    }

    pub(super) fn keep_marked_take(&mut self) -> Result<Outcome> {
        let outcome = self.execute_authored(self.playback.takes().keep_selection().into())?;
        self.playback.take_cursor(TakeGesture::Finish);
        Ok(outcome)
    }

    pub(super) fn launch_part(&mut self, slot: usize) -> Result<Outcome> {
        let lane = self
            .editor
            .input()
            .lane_layer()
            .context("Lane layer closed")?;
        let entry = self.playback.lane_launch_at(lane, slot)?;
        let out = self.execute_live(LiveOp::Launch {
            lane,
            entry,
            at: None,
        })?;
        self.editor.consume_lane_layer();
        Ok(out)
    }

    pub(super) fn review_stage(&mut self) -> Result<Outcome> {
        use crate::live_session::Review;
        match self.playback.review_stage()? {
            Review::Notice(message) => {
                self.set_status(message);
                Ok(Outcome::default())
            }
            Review::Pending => {
                let origin = self.editor.workspace().radial_origin();
                self.open_radial(RadialTarget::Leader(RadialLeader::Stage), origin)
            }
        }
    }

    pub(super) fn toggle_midi_record(&mut self) -> Result<Outcome> {
        self.playback.finish_gesture();
        let update = self.hardware.toggle_midi_record(self.playback.playing());
        let mut out = self.device_outcome(update);
        self.sync_midi_feedback(&mut out);
        Ok(out)
    }

    pub(super) fn save_groove(&mut self, id: Option<Id>) -> Result<Outcome> {
        let Some(device) = id.or_else(|| {
            self.editor
                .active_filter_device(self.document().authored_project())
        }) else {
            self.set_status("Select a Filter effect first");
            return Ok(Outcome::default());
        };
        self.show_groove_export(device)
    }

    fn select_browser_sample(&mut self, request: SampleRequest, accept: bool) -> Result<Outcome> {
        if self.editor.overlays().browser().is_some()
            && self.assets.request_sample(&self.io, request)?
        {
            self.editor.sample_selection_result(None);
            return if accept {
                self.sample_intent(SampleIntent::Accept)
            } else {
                self.audition(AuditionRequest::EndPreview)
            };
        }
        Ok(Outcome::default())
    }
}
