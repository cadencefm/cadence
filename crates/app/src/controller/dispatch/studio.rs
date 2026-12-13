//! Studio names choices in the current session. Resolve once at invocation,
//! then hand the resulting intent to the owner of that transition.
use crate::clipboard::ClipboardOp;
use crate::controller::dispatch::SelectionEdit;
use crate::controller::editor::Reply;
use crate::workspace::{Visit, Zoom};
use crate::*;

impl StudioCommand {
    pub(super) fn resolve(
        self,
        editor: &mut Editor,
        playback: &Playback,
        assets: &AssetCatalogs,
        tab: DevicesTab,
    ) -> Result<Reply> {
        use preferences::{Adjustment, Change};
        use StudioCommand::*;
        let doc = playback.document();
        let project = doc.project();
        let workspace = editor.workspace();
        let selected = workspace.selection();
        let fields = value_editor::Fields::new(playback, workspace, assets);
        let node = || selected.node().context("Select material");
        let lane = || editor.focused_lane().context("Select a lane");
        Ok(match self {
            DismissOverlay => Reply::Dismiss,
            LeaveJam => Reply::Jam(false),
            ToggleJam => Reply::Jam(editor.input().mode() != WorkspaceMode::Jam),
            OpenPalette => Reply::Palette,
            ToggleHelp if editor.show_help() => Reply::Dismiss,
            ToggleHelp => Reply::command(Self::HELP),
            Cut => Reply::Clipboard(ClipboardOp::Cut),
            Copy => Reply::Clipboard(ClipboardOp::Copy),
            Paste | PasteInPlace => Reply::Clipboard(ClipboardOp::Paste {
                after: matches!(self, Paste),
            }),
            SelectAllContext => editor.select_all(project)?,
            OpenSaveAs => Reply::command(editor.save_as_command(tab)),
            PlayOrStopPreview => match playback.playback_toggle() {
                preview::PlaybackToggle::Play => Reply::command(Action::Play { playing: true }),
                preview::PlaybackToggle::Pause => Reply::command(Action::Play { playing: false }),
                preview::PlaybackToggle::StopPreview => {
                    Reply::Audition(AuditionRequest::EndPreview)
                }
            },
            SongProperties { row, edit } => editor.open_song_properties(project, row, edit),
            BrowsePresets(rack) => Reply::Presets(rack),
            BrowseFilterGrooves(device) => Reply::Grooves(device),
            RenameEntity(entity) => fields.begin_rename_entity(entity)?,
            DeleteEntity(entity) => editor.request_delete_entity(doc, entity)?,
            KeepLiveValue { target, flatten } => Reply::command(Action::KeepLiveValue {
                target: target.context("No active live value to keep")?,
                flatten,
            }),
            KeepAllLiveValues { flatten } => Reply::command(Action::KeepAllLiveValues { flatten }),
            ReleaseLiveValues => Reply::command(Action::ReleaseLiveValues),
            SetSectionConductor(Some(section), slot) => {
                Reply::OpenParameter(ParamRef::Section { section, slot })
            }
            SetSectionConductor(None, slot) => {
                editor.open_section_conductor_slot_picker(doc, slot)?
            }
            SetSongTimeSignature => fields.begin_song_time_signature_value_input(String::new())?,
            SetSectionTimeSignature(section) => {
                fields.begin_section_time_signature_value_input(section, String::new())?
            }
            SetNoteSubStepOffset => fields.begin_note_offset_value_input()?,
            PinValue(scope) => editor.open_pin_value_picker(
                Parameters::for_edit(playback, assets, workspace.arrange().step),
                scope,
            )?,
            SetPlacementContext(placement) => {
                editor.open_placement_context_picker(doc, placement)?
            }
            AddEffect { rack, kind } => Reply::command(Action::AddEffect { rack, kind }),
            OpenDefaultScale => editor.open_settings_row(SettingsCoreRow::DefaultScale),
            CycleTopBarMeter => Reply::Setting(Change::Row(
                SettingsCoreRow::TopBarMeter,
                Adjustment::step(1, false),
            )),
            ToggleArrangeLaneMeters => Reply::Setting(Change::Row(
                SettingsCoreRow::ArrangeLaneMeters,
                Adjustment::step(1, false),
            )),
            JumpSection(section) => Reply::command(Action::JumpSection { section, at: None }),
            LoopSection(section) => Reply::command(Action::LoopSection { section }),
            PlaceSection {
                section,
                start_step,
            } => Reply::command(Action::PlaceSection {
                section,
                start_step,
            }),
            UnplaceSection(instance) => Reply::command(Action::UnplaceSection { instance }),
            CaptureSection { section, at_step } => {
                Reply::command(Action::CaptureSection { section, at_step })
            }
            DetachSection { section, at_step } => Reply::command(Action::DetachSection {
                section,
                at_step: Some(at_step),
            }),
            OwnSectionBlock(id) => Reply::command(Action::OwnSectionBlock {
                placement: Some(id),
            }),
            RevertSectionBlock(placement) => {
                Reply::command(Action::RevertSectionBlock { placement })
            }
            SilenceLaneAtCursor => Reply::command(workspace.silence_lane_at_cursor(doc)?),
            ToggleFoldSharedLanes => editor.toggle_fold(project),
            ExtractRhythm(source) => Reply::command(Action::ExtractRhythm {
                source: source.context("Select a Notes node to extract rhythm from")?,
                name: None,
            }),
            ExtractContour(source) => Reply::command(Action::ExtractContour {
                source: source.context("Select a Notes node to extract contour from")?,
                name: None,
            }),
            OpenPlacement(placement) => Reply::command(Action::SelectPlacement { placement }),
            OpenMacro { index, binding } => Reply::Visit(Visit::Macro { index, binding }),
            OpenSection(id) => Reply::Visit(Visit::Section { id, focus: true }),
            OpenNode(node) => Reply::command(Action::SelectNode { node }),
            OpenRack(rack) => Reply::command(Action::SelectRack { rack }),
            OpenEffect(device) => Reply::command(Action::SelectEffect { device }),
            OpenLane(id) => Reply::Visit(Visit::ScoreLane(id)),
            InspectLane(lane) => Reply::command(Action::SelectLane { lane }),
            ReplacePlacement(id, what) => editor.open_replace(doc, id, what)?,
            SaveConfig => Reply::Setting(Change::Save),
            SaveActive if editor.devices_focused() => Reply::Setting(Change::Save),
            SaveActive if editor.take_focused() => Reply::command(Action::SaveTake { path: None }),
            SaveActive => Reply::SaveProject,
            ReviewStage => Reply::ReviewStage,
            MidiLearn => Reply::Learn(None),
            QuickAddLane => Reply::Select(SelectionEdit::AddLane),
            ToggleMidiRecord => Reply::MidiRecord,
            ForkFilterGroove => editor.fork_active_filter_groove(doc, assets)?,
            SaveFilterGroove => Reply::SaveGroove(None),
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
                fields.begin_rename_entity(EntityRef::Effect(id))?
            }
            RenameNode => fields.begin_rename_entity(EntityRef::Node(node()?))?,
            RenameLane => fields.begin_rename_entity(EntityRef::Lane(
                selected.lane().context("Select a lane to rename")?,
            ))?,
            ReloadSamples => Reply::command(Action::ReloadSamples),
            ReloadPresets => Reply::command(Action::ReloadPresets),
            BrowseSamples => Reply::Browse(editor.browser_target(project)?),
            Sample { target, command } => Reply::SampleCommand(target, command),
            Transport(command) => command.resolve(editor, playback, assets)?,
            ToggleForm => Reply::command(WorkspaceOp::ToggleForm),
            GoDeck(kind) => Reply::command(WorkspaceOp::OpenDeck(kind)),
            GoDevices(tab) | SetDevicesTab(tab) => Reply::Devices {
                tab,
                open: matches!(self, GoDevices(_)),
            },
            SetRackTab(tab) => editor.rack_tab(project, tab),
            SetGraphMode(mode) => editor.graph_mode(mode),
            AudioPanic => Reply::command(Action::AudioPanic),
            RestartAudio => Reply::command(Action::RestartAudio),
            RescanAudio => Reply::command(Action::RescanAudio),
            ToggleOutputMonitor => {
                Reply::command(WorkspaceOp::SetMonitor(!workspace.monitor_visible()))
            }
            KeepFocusedOverride if editor.take_focused() => Reply::KeepMarkedTake,
            KeepFocusedOverride => Reply::command(Action::KeepOverride {
                lane: Some(lane()?),
            }),
            KeepAllOverrides => Reply::command(Action::KeepOverride { lane: None }),
            ReleaseFocusedLane => Reply::command(Action::Release {
                lane: lane()?,
                at: None,
            }),
            ReleaseAllLanes => Reply::command(Action::ReleaseAll { at: None }),
            LayoutPreset(index) => Reply::command(WorkspaceOp::ApplyWorkspacePreset(
                layout::WorkspacePreset::from_index(index).context("Unknown workspace preset")?,
            )),
            ToggleZoom => Reply::command(WorkspaceOp::ToggleTileZoom(workspace.layout().focus())),
            ZoomViewIn => Reply::Zoom(Zoom::In),
            ZoomViewOut => Reply::Zoom(Zoom::Out),
            ZoomViewReset => Reply::Zoom(Zoom::Reset),
            ToggleLoop => Reply::command(Action::ToggleLoop),
            DiscardTake => Reply::command(Action::DiscardTake),
            CreateNode => editor.begin_create(),
            DeriveNode => editor.begin_authoring(Draft::derive(selected.node()))?,
            VaryNode if workspace.arrange_canvas_focused() && selected.placement().is_some() => {
                Reply::Select(SelectionEdit::VaryPlacement(
                    selected.placement().context("Select a placement")?,
                ))
            }
            VaryNode => Reply::command(Action::VaryNode {
                base: node()?,
                name: None,
            }),
            DetachNode => Reply::command(Action::DetachNode {
                node: node()?,
                name: None,
            }),
            ForkNode => Reply::command(Action::ForkNode {
                source: node()?,
                name: None,
            }),
            FreezeNode(id) => Reply::command(Workflow(WorkflowKind::FreezeNode(id))),
            DeleteNode => Reply::command(DeleteEntity(EntityRef::Node(node()?))),
            ToggleTransformBypass => {
                Reply::Command(Command::ToggleBypass(BypassTarget::Node(node()?)))
            }
            AddControlTransform | AddVelocityTransform | WrapTransform => editor.wrap(doc, self)?,
            OpenInspect => editor.open_card_overlay(OverlayCard::Inspect, 0),
            NewProject => Reply::NewProject,
            Workflow(kind) => editor.begin_workflow(playback, assets, kind)?,
            FileHub(target) => Reply::Hub(target),
            OpenSettings => editor.open_settings_row(SettingsCoreRow::Theme),
            SetTheme(theme) => Reply::Setting(Change::Theme(theme)),
            OpenHelp { tab, scroll } => Reply::Help(tab, scroll),
            OpenAssets => editor.open_card_overlay(OverlayCard::Assets, 0),
            Quit => Reply::Quit,
            Undo => Reply::command(Action::Undo),
            Redo => Reply::command(Action::Redo),
        })
    }
}

impl TransportCommand {
    fn resolve(
        self,
        editor: &mut Editor,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<Reply> {
        let doc = playback.document();
        Ok(match self {
            Self::ToggleFollow => Reply::command(Action::ToggleFollow),
            Self::CueBar => value_editor::Fields::new(playback, editor.workspace(), assets)
                .begin_cue_bar_value_input(playback.song_step_heard())?,
            Self::LoopSection => {
                let placed = doc
                    .placed_section_at(editor.workspace().arrange().step)
                    .context("Move onto a section to loop")?;
                Reply::command(Action::SetLoopRegion {
                    start_step: placed.start_step,
                    length_steps: placed.length_steps,
                })
            }
            Self::ClearLoop => Reply::command(Action::ClearLoop),
            Self::CancelAllPending => Reply::command(Action::CancelPending { all: true }),
            Self::CycleLaunchBoundary => {
                Reply::Timing(TimingChange::Nudge(TimingField::Launch, 1, false))
            }
            Self::OpenCyclePicker => editor.open_cycle_boundary_picker(doc)?,
            Self::ToggleEditTiming => {
                Reply::Timing(TimingChange::Nudge(TimingField::Edits, 1, false))
            }
            Self::CycleEndRule => Reply::command(Action::SetEndRule {
                rule: playback.end_rule().next(),
            }),
            Self::Stop => Reply::command(Action::Stop),
            Self::ToggleTakeArmed => Reply::command(Action::ToggleTakeArmed),
            Self::RestartLoop => Reply::command(Action::RestartLoop),
            Self::ToggleAudioRecord => Reply::command(Action::ToggleAudioRecord),
            Self::OpenRecordDialog => Reply::command(StudioCommand::Workflow(WorkflowKind::Record)),
            Self::CycleInputMonitor => Reply::command(Action::CycleInputMonitor),
            Self::CueCursor { play } => Reply::command(Action::CueSelection { play }),
            Self::ClearMeters => Reply::command(Action::ClearMeters { rack: None }),
            Self::OpenBounceDialog => Reply::command(StudioCommand::Workflow(WorkflowKind::Bounce)),
        })
    }
}
