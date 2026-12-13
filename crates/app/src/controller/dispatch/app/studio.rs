//! Studio names choices in the current session. Resolve once at invocation,
//! then hand the resulting intent directly to the owning capability handler.
use crate::clipboard::ClipboardOp;
use crate::controller::dispatch::SelectionEdit;
use crate::controller::editor::owner::SelectAllOutcome;
use crate::controller::editor::picker::SectionConductorStart;
use crate::controller::editor::verbs::DeleteOutcome;
use crate::workspace::{Visit, Zoom};
use crate::*;

impl App {
    pub(super) fn execute_studio(&mut self, command: StudioCommand) -> Result<Outcome> {
        use preferences::{Adjustment, Change};
        use StudioCommand::*;
        let doc = self.playback.document();
        let project = doc.project();
        let workspace = self.editor.workspace();
        let selected = workspace.selection();
        let node = || selected.node().context("Select material");
        let lane = || self.editor.focused_lane().context("Select a lane");
        let tab = self.hardware.capture().devices().tab;
        match command {
            DismissOverlay => self.dismiss(),
            EnterJam => self.change_performance_mode(true),
            LeaveJam => self.change_performance_mode(false),
            ToggleJam => {
                self.change_performance_mode(self.editor.input().mode() != WorkspaceMode::Jam)
            }
            OpenPalette => {
                self.open_palette();
                Ok(Outcome::default())
            }
            ToggleHelp if self.editor.show_help() => self.dismiss(),
            ToggleHelp => self.execute_studio(StudioCommand::HELP),
            Cut => self.with_authored_song(|app| app.apply_clipboard(ClipboardOp::Cut)),
            Copy => self.with_authored_song(|app| app.apply_clipboard(ClipboardOp::Copy)),
            Paste | PasteInPlace => {
                let after = matches!(command, Paste);
                self.with_authored_song(|app| app.apply_clipboard(ClipboardOp::Paste { after }))
            }
            SelectAllContext => {
                let project = self.document().project().clone();
                match self.editor.select_all(&project)? {
                    SelectAllOutcome::TakeAll => self.execute_live(LiveOp::Take(TakeGesture::All)),
                    SelectAllOutcome::CopySelection => self
                        .with_authored_song(|app| app.apply_clipboard(ClipboardOp::CopySelection)),
                    SelectAllOutcome::RadialTarget => self.open_radial_target(),
                }
            }
            OpenSaveAs => {
                let next = self.editor.save_as_command(tab);
                self.execute_studio(next)
            }
            PlayOrStopPreview => self.play_or_stop_preview(),
            SetPlayback(target) => self.execute_playback_toggle(target),
            SongProperties { row, edit } => {
                let label =
                    self.editor
                        .open_song_properties(self.playback.document().project(), row, edit);
                self.set_status(label);
                Ok(Outcome::default())
            }
            BrowsePresets(rack) => self.browse_presets(rack),
            BrowseFilterGrooves(device) => self.browse_grooves(device),
            RenameEntity(entity) => {
                let prompt = self.fields().begin_rename_entity(entity)?;
                Ok(self.present_prompt(prompt))
            }
            DeleteEntity(entity) => match self
                .editor
                .request_delete_entity(self.playback.document(), entity)?
            {
                DeleteOutcome::Confirm(message) => {
                    self.feedback.show(message);
                    Ok(Outcome::default())
                }
                DeleteOutcome::Author(op) => self.execute_authored(*op),
                DeleteOutcome::RemoveZone { rack, zone } => self.with_authored_song(|app| {
                    app.edit_zone(Some(rack), Some(zone), zones::ZoneEdit::Remove)
                }),
            },
            KeepLiveValue { target, flatten } => {
                let target = target.context("No active live value to keep")?;
                self.execute_authored(ParamOp::KeepLiveValue { target, flatten }.into())
            }
            KeepAllLiveValues { flatten } => {
                self.execute_authored(ParamOp::KeepAllLiveValues { flatten }.into())
            }
            ReleaseLiveValues => self.execute_live(LiveOp::ReleaseLiveValues),
            SetSectionConductor(Some(section), slot) => {
                self.open_parameter_input(ParamRef::Section { section, slot })
            }
            SetSectionConductor(None, slot) => {
                match self
                    .editor
                    .open_section_conductor_slot_picker(self.playback.document(), slot)?
                {
                    SectionConductorStart::Picker(label) => {
                        self.feedback.show(label);
                        Ok(Outcome::default())
                    }
                    SectionConductorStart::OpenParameter(address) => {
                        self.open_parameter_input(address)
                    }
                }
            }
            SetSongTimeSignature => {
                let prompt = self
                    .fields()
                    .begin_song_time_signature_value_input(String::new())?;
                Ok(self.present_prompt(prompt))
            }
            SetSectionTimeSignature(section) => {
                let prompt = self
                    .fields()
                    .begin_section_time_signature_value_input(section, String::new())?;
                Ok(self.present_prompt(prompt))
            }
            SetNoteSubStepOffset => {
                let prompt = self.fields().begin_note_offset_value_input()?;
                Ok(self.present_prompt(prompt))
            }
            PinValue(scope) => {
                let params = Parameters::for_edit(
                    &self.playback,
                    &self.assets,
                    self.editor.workspace().arrange().step,
                );
                let label = self.editor.open_pin_value_picker(params, scope)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            SetPlacementContext(placement) => {
                let label = self
                    .editor
                    .open_placement_context_picker(self.playback.document(), placement)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            AddEffect { rack, kind } => {
                self.execute_authored(RackOp::AddEffect { rack, kind }.into())
            }
            OpenDefaultScale => {
                let label = self.editor.open_settings_row(SettingsCoreRow::DefaultScale);
                self.set_status(label);
                Ok(Outcome::default())
            }
            CycleTopBarMeter => self.change_preference(Change::Row(
                SettingsCoreRow::TopBarMeter,
                Adjustment::step(1, false),
            )),
            ToggleArrangeLaneMeters => self.change_preference(Change::Row(
                SettingsCoreRow::ArrangeLaneMeters,
                Adjustment::step(1, false),
            )),
            JumpSection(section) => self.execute_live(LiveOp::JumpSection { section, at: None }),
            LoopSection(section) => self.execute_live(LiveOp::Loop(LoopChange::Section(section))),
            PlaceSection {
                section,
                start_step,
            } => self.execute_authored(
                ScoreEdit::PlaceSection {
                    section,
                    start_step,
                }
                .into(),
            ),
            UnplaceSection(instance) => {
                self.execute_authored(ScoreEdit::UnplaceSection { instance }.into())
            }
            CaptureSection { section, at_step } => {
                self.execute_authored(ScoreEdit::CaptureSection { section, at_step }.into())
            }
            DetachSection { section, at_step } => self.execute_authored(
                ScoreEdit::DetachSection {
                    section,
                    at_step: Some(at_step),
                }
                .into(),
            ),
            OwnSectionBlock(id) => self.execute_authored(
                ScoreEdit::OwnSectionBlock {
                    placement: Some(id),
                }
                .into(),
            ),
            RevertSectionBlock(placement) => {
                self.execute_authored(ScoreEdit::RevertSectionBlock { placement }.into())
            }
            SilenceLaneAtCursor => {
                let edit = workspace.silence_lane_at_cursor(doc)?;
                self.execute_authored(edit.into())
            }
            ToggleFoldSharedLanes => {
                let label = self.editor.toggle_fold(self.playback.document().project());
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            ExtractRhythm(source) => {
                let source = source.context("Select a Notes node to extract rhythm from")?;
                self.execute_authored(MaterialEdit::ExtractRhythm { source, name: None }.into())
            }
            ExtractContour(source) => {
                let source = source.context("Select a Notes node to extract contour from")?;
                self.execute_authored(MaterialEdit::ExtractContour { source, name: None }.into())
            }
            OpenPlacement(placement) => self.execute_view(ViewOp::SelectPlacement { placement }),
            OpenMacro { index, binding } => self.visit(Visit::Macro { index, binding }),
            OpenSection(id) => self.visit(Visit::Section { id, focus: true }),
            OpenNode(node) => self.execute_view(ViewOp::SelectNode { node }),
            OpenRack(rack) => self.execute_view(ViewOp::SelectRack { rack }),
            OpenEffect(device) => self.execute_view(ViewOp::SelectEffect { device }),
            OpenLane(id) => self.visit(Visit::ScoreLane(id)),
            InspectLane(lane) => self.execute_view(ViewOp::SelectLane { lane }),
            ReplacePlacement(id, what) => {
                let label = self
                    .editor
                    .open_replace(self.playback.document(), id, what)?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            SaveConfig => self.change_preference(Change::Save),
            SaveActive if self.editor.devices_focused() => self.change_preference(Change::Save),
            SaveActive if self.editor.take_focused() => {
                self.execute_session(SessionOp::SaveTake { path: None })
            }
            SaveActive => self.save_document(document::SaveRequest::Current(None)),
            ReviewStage => self.review_stage(),
            MidiLearn => self.midi_learn(None),
            QuickAddLane => self.apply_selection_edit(SelectionEdit::AddLane),
            ToggleMidiRecord => self.toggle_midi_record(),
            ForkFilterGroove => {
                let edit = self
                    .editor
                    .fork_active_filter_groove(self.playback.document(), &self.assets)?;
                self.apply_selection_edit(edit)
            }
            SaveFilterGroove => self.save_groove(None),
            RenameEffect => {
                let id = workspace
                    .focused_effect(project)
                    .or_else(|| {
                        project
                            .rack_chain(selected.rack())?
                            .first()
                            .map(|dev| dev.id)
                    })
                    .context("Select an effect to rename")?;
                let prompt = self.fields().begin_rename_entity(EntityRef::Effect(id))?;
                Ok(self.present_prompt(prompt))
            }
            RenameNode => {
                let id = node()?;
                let prompt = self.fields().begin_rename_entity(EntityRef::Node(id))?;
                Ok(self.present_prompt(prompt))
            }
            RenameLane => {
                let id = selected.lane().context("Select a lane to rename")?;
                let prompt = self.fields().begin_rename_entity(EntityRef::Lane(id))?;
                Ok(self.present_prompt(prompt))
            }
            ReloadSamples => self.execute_session(SessionOp::ReloadSamples),
            ReloadPresets => self.execute_session(SessionOp::ReloadPresets),
            BrowseSamples => {
                let target = self.editor.browser_target(project)?;
                self.with_authored_song(|app| app.browse_samples(target))
            }
            Sample { target, command } => self.sample_command(target, command),
            Transport(command) => self.execute_transport(command),
            ToggleForm => self.execute_view(ViewOp::Workspace(WorkspaceOp::ToggleForm)),
            GoDeck(kind) => self.execute_view(ViewOp::Workspace(WorkspaceOp::OpenDeck(kind))),
            GoDevices(tab) => self.open_device_tab(tab, true),
            SetDevicesTab(tab) => self.open_device_tab(tab, false),
            SetRackTab(tab) => {
                let label = self
                    .editor
                    .rack_tab(self.playback.document().project(), tab);
                self.hardware.reset_midi_pickup();
                self.set_status(label);
                Ok(Outcome::default())
            }
            SetGraphMode(mode) => {
                let label = self.editor.graph_mode(mode);
                self.set_status(label);
                Ok(Outcome::default())
            }
            AudioPanic => self.execute_live(LiveOp::AudioPanic),
            RestartAudio => self.execute_hardware(HardwareOp::RestartAudio),
            RescanAudio => self.execute_hardware(HardwareOp::RescanAudio),
            ToggleOutputMonitor => {
                let visible = !workspace.monitor_visible();
                self.execute_view(ViewOp::Workspace(WorkspaceOp::SetMonitor(visible)))
            }
            KeepFocusedOverride if self.editor.take_focused() => self.keep_marked_take(),
            KeepFocusedOverride => {
                let lane = lane()?;
                self.execute_authored(ParamOp::KeepOverride { lane: Some(lane) }.into())
            }
            KeepAllOverrides => self.execute_authored(ParamOp::KeepOverride { lane: None }.into()),
            ReleaseFocusedLane => {
                let lane = lane()?;
                self.execute_live(LiveOp::Release { lane, at: None })
            }
            ReleaseAllLanes => self.execute_live(LiveOp::ReleaseAll { at: None }),
            LayoutPreset(index) => {
                let preset = layout::WorkspacePreset::from_index(index)
                    .context("Unknown workspace preset")?;
                self.execute_view(ViewOp::Workspace(WorkspaceOp::ApplyWorkspacePreset(preset)))
            }
            ToggleZoom => {
                let tile = workspace.layout().focus();
                self.execute_view(ViewOp::Workspace(WorkspaceOp::ToggleTileZoom(tile)))
            }
            ZoomViewIn => {
                self.zoom_focused(Zoom::In);
                Ok(Outcome::default())
            }
            ZoomViewOut => {
                self.zoom_focused(Zoom::Out);
                Ok(Outcome::default())
            }
            ZoomViewReset => {
                self.zoom_focused(Zoom::Reset);
                Ok(Outcome::default())
            }
            ToggleLoop => self.execute_live(LiveOp::Loop(LoopChange::Toggle)),
            DiscardTake => self.execute_session(SessionOp::DiscardTake),
            CreateNode => {
                let sheet = self.editor.begin_create();
                self.present_sheet(sheet)
            }
            DeriveNode => {
                let sheet = self.editor.begin_authoring(Draft::derive(selected.node()));
                self.present_sheet(sheet)
            }
            VaryNode if workspace.arrange_canvas_focused() && selected.placement().is_some() => {
                let placement = selected.placement().context("Select a placement")?;
                self.apply_selection_edit(SelectionEdit::VaryPlacement(placement))
            }
            VaryNode => {
                let base = node()?;
                self.execute_authored(MaterialEdit::VaryNode { base, name: None }.into())
            }
            DetachNode => {
                let id = node()?;
                self.execute_authored(
                    MaterialEdit::DetachNode {
                        node: id,
                        name: None,
                    }
                    .into(),
                )
            }
            ForkNode => {
                let source = node()?;
                self.execute_authored(MaterialEdit::ForkNode { source, name: None }.into())
            }
            FreezeNode(id) => self.execute_studio(Workflow(WorkflowKind::FreezeNode(id))),
            DeleteNode => {
                let id = node()?;
                self.execute_studio(DeleteEntity(EntityRef::Node(id)))
            }
            ToggleTransformBypass => {
                let id = node()?;
                self.execute_toggle_bypass(BypassTarget::Node(id))
            }
            AddControlTransform | AddVelocityTransform | WrapTransform => {
                let sheet = self.editor.wrap(self.playback.document(), command)?;
                self.present_sheet(sheet)
            }
            OpenInspect => {
                let label = self.editor.open_card_overlay(OverlayCard::Inspect, 0);
                self.set_status(label);
                Ok(Outcome::default())
            }
            NewProject => self.request_new_project(),
            Workflow(kind) => {
                let sheet = self
                    .editor
                    .begin_workflow(&self.playback, &self.assets, kind)?;
                self.present_sheet(sheet)
            }
            FileHub(target) => {
                self.open_file_hub(target);
                Ok(Outcome::default())
            }
            OpenSettings => {
                let label = self.editor.open_settings_row(SettingsCoreRow::Theme);
                self.set_status(label);
                Ok(Outcome::default())
            }
            SetTheme(theme) => self.change_preference(Change::Theme(theme)),
            OpenHelp { tab, scroll } => {
                self.open_help(tab, scroll);
                Ok(Outcome::default())
            }
            OpenAssets => {
                let label = self.editor.open_card_overlay(OverlayCard::Assets, 0);
                self.set_status(label);
                Ok(Outcome::default())
            }
            Quit => Ok(self.request_quit()),
            Undo => self.execute_authored(HistoryStep::Undo.into()),
            Redo => self.execute_authored(HistoryStep::Redo.into()),
        }
    }

    fn execute_transport(&mut self, command: TransportCommand) -> Result<Outcome> {
        let doc = self.playback.document();
        match command {
            TransportCommand::ToggleFollow => self.execute_live(LiveOp::toggle_follow()),
            TransportCommand::CueBar => {
                let prompt = self
                    .fields()
                    .begin_cue_bar_value_input(self.playback.song_step_heard())?;
                Ok(self.present_prompt(prompt))
            }
            TransportCommand::LoopSection => {
                let placed = doc
                    .placed_section_at(self.editor.workspace().arrange().step)
                    .context("Move onto a section to loop")?;
                self.execute_live(LiveOp::Loop(LoopChange::Span {
                    start: placed.start_step,
                    length: placed.length_steps,
                }))
            }
            TransportCommand::ClearLoop => self.execute_live(LiveOp::Loop(LoopChange::Clear)),
            TransportCommand::CancelAllPending => {
                self.execute_live(LiveOp::CancelPending { all: true })
            }
            TransportCommand::CycleLaunchBoundary => {
                self.apply_timing(TimingChange::Nudge(TimingField::Launch, 1, false))
            }
            TransportCommand::OpenCyclePicker => {
                let label = self
                    .editor
                    .open_cycle_boundary_picker(self.playback.document())?;
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            TransportCommand::ToggleEditTiming => {
                self.apply_timing(TimingChange::Nudge(TimingField::Edits, 1, false))
            }
            TransportCommand::CycleEndRule => self.execute_authored(
                ScoreEdit::SetEndRule {
                    rule: self.playback.end_rule().next(),
                }
                .into(),
            ),
            TransportCommand::Stop => self.execute_live(LiveOp::Stop),
            TransportCommand::ToggleTakeArmed => self.execute_live(LiveOp::toggle_take_armed()),
            TransportCommand::SetTakeArmed(armed) => {
                self.execute_live(LiveOp::TakeArmed(SwitchIntent::Set(armed)))
            }
            TransportCommand::RestartLoop => self.execute_live(LiveOp::RestartLoop),
            TransportCommand::ToggleAudioRecord => {
                self.execute_hardware(HardwareOp::ToggleAudioRecord)
            }
            TransportCommand::OpenRecordDialog => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::Record))
            }
            TransportCommand::CycleInputMonitor => {
                self.execute_hardware(HardwareOp::CycleInputMonitor)
            }
            TransportCommand::CueCursor { play } => {
                self.execute_live(LiveOp::CueSelection { play })
            }
            TransportCommand::ClearMeters => self.execute_live(LiveOp::ClearMeters { rack: None }),
            TransportCommand::OpenBounceDialog => {
                self.execute_studio(StudioCommand::Workflow(WorkflowKind::Bounce))
            }
        }
    }
}
