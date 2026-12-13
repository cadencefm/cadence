//! Resolve workspace-relative commands at invocation.
use crate::*;

impl StudioCommand {
    pub(super) fn execute(self, app: &mut App) -> Result<Outcome> {
        use StudioCommand::*;
        match self {
            DismissOverlay => return app.dismiss_active_overlay(),
            LeaveJam => return app.set_performance_mode(false),
            ToggleJam => return app.set_performance_mode(app.input().mode() != WorkspaceMode::Jam),
            OpenPalette => app.open_palette(String::new()),
            ToggleHelp => app.toggle_help(),
            Cut => return app.cut_selection(),
            Copy => return app.copy_selection(),
            Paste => return app.paste_selection(),
            PasteInPlace => return app.paste_in_place(),
            SelectAllContext => return app.select_all_context(),
            OpenSaveAs => return app.save_as_command().execute(app),
            PlayOrStopPreview => return app.playback_toggle().execute(app),
            SongProperties { row, edit } => app.open_song_properties(row, edit),
            BrowsePresets(rack) => return app.open_preset_browser_for(rack),
            SavePreset => app.open_save_preset_flow(),
            BrowseFilterGrooves(device) => return app.browse_filter_grooves(device),
            RenameEntity(entity) => return app.begin_rename_entity(entity),
            DeleteEntity(entity) => return app.request_delete_entity(entity),
            KeepLiveValue { target, flatten } => {
                return app.apply(Action::KeepLiveValue {
                    target: target.context("No active live value to keep")?,
                    flatten,
                })
            }
            KeepAllLiveValues { flatten } => {
                return app.apply(Action::KeepAllLiveValues { flatten })
            }
            ReleaseLiveValues => return app.apply(Action::ReleaseLiveValues),
            SetSectionConductor(Some(section), slot) => {
                return app
                    .begin_param_value_input(ParamRef::Section { section, slot }, String::new())
            }
            SetSectionConductor(None, slot) => return app.open_section_conductor_slot_picker(slot),
            SetSongTimeSignature => {
                return app.begin_song_time_signature_value_input(String::new())
            }
            SetSectionTimeSignature(section) => {
                return app.begin_section_time_signature_value_input(section, String::new())
            }
            SetNoteSubStepOffset => return app.begin_note_offset_value_input(),
            PinValue(scope) => return app.open_pin_value_picker(scope),
            SetPlacementContext(placement) => return app.open_placement_context_picker(placement),
            AddEffect { rack, kind } => return app.apply(Action::AddEffect { rack, kind }),
            OpenDefaultScale => app.open_settings_row(SettingsCoreRow::DefaultScale),
            CycleTopBarMeter => app.cycle_top_bar_meter(1),
            ToggleArrangeLaneMeters => {
                app.set_arrange_lane_meters_visible(!app.config().show_arrange_lane_meters)
            }
            JumpSection(section) => return app.apply(Action::JumpSection { section, at: None }),
            LoopSection(section) => {
                let placed = app
                    .next_instance_of(section)
                    .context("Section is not placed")?;
                app.move_score_cursor(None, placed.start_step);
                return app.apply(TransportCommand::LoopSection);
            }
            PlaceSection {
                section,
                start_step,
            } => {
                return app.apply(Action::PlaceSection {
                    section,
                    start_step,
                })
            }
            UnplaceSection(instance) => return app.apply(Action::UnplaceSection { instance }),
            CaptureSection { section, at_step } => {
                return app.apply(Action::CaptureSection { section, at_step })
            }
            DetachSection { section, at_step } => {
                return app.apply(Action::DetachSection {
                    section,
                    at_step: Some(at_step),
                })
            }
            OwnSectionBlock(id) => {
                return app.apply(Action::OwnSectionBlock {
                    placement: Some(id),
                })
            }
            RevertSectionBlock(placement) => {
                return app.apply(Action::RevertSectionBlock { placement })
            }
            SilenceLaneAtCursor => return app.silence_lane_at_cursor(),
            ToggleFoldSharedLanes => return app.toggle_fold_shared_lanes(),
            ExtractRhythm(node) => {
                return app.apply(Action::ExtractRhythm {
                    source: node.context("Select a Notes node to extract rhythm from")?,
                    name: None,
                })
            }
            ExtractContour(node) => {
                return app.apply(Action::ExtractContour {
                    source: node.context("Select a Notes node to extract contour from")?,
                    name: None,
                })
            }
            OpenSection(id) => app.open_section_detail(id, true),
            OpenNode(node) => return app.apply(Action::SelectNode { node }),
            OpenRack(rack) => return app.apply(Action::SelectRack { rack }),
            OpenEffect(device) => return app.apply(Action::SelectEffect { device }),
            OpenLane(lane) => return app.open_lane_in_score(lane),
            InspectLane(lane) => return app.apply(Action::SelectLane { lane }),
            ReplacePlacement(id, what) => return app.open_replace(id, what),
            SaveActive if app.devices_focused() => {
                app.save_config()?;
            }
            SaveConfig => {
                app.save_config()?;
            }
            SaveActive if app.take_focused() => return app.quick_save_take(),
            SaveActive => return app.request_save(None),
            ReviewStage => return app.apply(Request::ReviewStage),
            MidiLearn => return Ok(app.toggle_midi_learn()),
            QuickAddLane => return app.quick_add_lane(),
            ToggleMidiRecord => return Ok(app.toggle_midi_record()),
            ForkFilterGroove => return app.fork_active_filter_groove(),
            SaveFilterGroove => return app.begin_save_active_filter_groove(),
            LoadFilterGrooveBank => app.open_file_hub_for_groove_bank_load(),
            RenameEffect => {
                let id = match app.detail() {
                    Detail::Effect(id) => Some(id),
                    _ => app
                        .focused_effect_for_reorder()
                        .or_else(|| match app.mixer_ui().slot() {
                            MixerSlot::Insert(idx) => app.mixer_focused_insert(idx),
                            _ => app.rack_chain(app.selected_rack()).first().map(|d| d.id),
                        }),
                }
                .context("Select or open an effect to rename")?;
                return app.begin_rename_entity(EntityRef::Effect(id));
            }
            RenameNode => {
                return app.begin_rename_entity(EntityRef::Node(
                    app.selected_node().context("Select a node to rename")?,
                ))
            }
            RenameLane => {
                return app.begin_rename_entity(EntityRef::Lane(
                    app.selected_lane().context("Select a lane to rename")?,
                ))
            }
            ReloadSamples => return app.apply(Action::ReloadSamples),
            ReloadPresets => {
                app.reload_presets_with_status();
            }
            BrowseSamples => return app.browse_samples(),
            Sample { target, command } => return command.execute(app, target),
            Transport(command) => return command.execute(app),
            ToggleForm => {
                if app.layout().find_kind(DeckKind::Arrange).is_none() {
                    app.open_deck(DeckKind::Arrange)?;
                }
                if let Some(tile) = app.layout().active_tile_id_for_kind(DeckKind::Arrange) {
                    app.toggle_tile_form(tile);
                }
            }
            GoDeck(kind) => return app.open_deck(kind),
            GoDevices(tab) => app.open_devices_tab(tab),
            AudioPanic => return app.apply(Action::AudioPanic),
            RestartAudio => return app.apply(Action::RestartAudio),
            RescanAudio => return app.apply(Action::RescanAudio),
            ToggleOutputMonitor => return app.toggle_output_monitor(),
            KeepFocusedOverride if app.take_focused() => return app.keep_take_selection(),
            KeepFocusedOverride => {
                return app.apply(Action::KeepOverride {
                    lane: Some(app.focused_lane().context("Select a lane to keep")?),
                })
            }
            KeepAllOverrides => return app.apply(Action::KeepOverride { lane: None }),
            ReleaseFocusedLane => {
                return app.apply(Action::Release {
                    lane: app.focused_lane().context("Select a lane to release")?,
                    at: None,
                })
            }
            ReleaseAllLanes => return app.apply(Action::ReleaseAll { at: None }),
            LayoutPreset(n) => app.apply_layout_preset(n),
            ToggleZoom => app.toggle_zoom(),
            ZoomViewIn => app.zoom_view(1),
            ZoomViewOut => app.zoom_view(-1),
            ZoomViewReset => app.zoom_view_reset(),
            ToggleLoop => return app.apply(Action::ToggleLoop),
            DiscardTake => return app.request_discard_take(),
            CreateNode => return app.begin_create(),
            DeriveNode => return app.begin_authoring(Draft::derive(app.selected_node())),
            VaryNode => {
                if let Some(id) = app
                    .selected_placement()
                    .filter(|_| app.arrange_canvas_focused())
                {
                    return app.vary_for_placement(id);
                }
                return app.apply(Action::VaryNode {
                    base: app.selected_node().context("Select a node to vary")?,
                    name: None,
                });
            }
            DetachNode => {
                let node = match app.selected_control().map(|c| c.target) {
                    Some(ControlTarget::Chain { node, .. }) => Some(node),
                    _ => app.selected_node(),
                }
                .context("Select a Variation or derived node to detach")?;
                return app.apply(Action::DetachNode { node, name: None });
            }
            ForkNode => {
                return app.apply(Action::ForkNode {
                    source: app.selected_node().context("Select a node to fork")?,
                    name: None,
                })
            }
            FreezeNode(node) => return app.begin_freeze(node),
            DeleteNode => {
                return app.request_delete_entity(EntityRef::Node(
                    app.selected_node().context("Select a node to delete")?,
                ))
            }
            ToggleTransformBypass => {
                let node = match app.selected_control().map(|c| c.target) {
                    Some(ControlTarget::Chain { node, .. })
                        if app
                            .node(node)
                            .is_some_and(|n| matches!(n.body, NodeBody::Apply { .. })) =>
                    {
                        node
                    }
                    _ => app
                        .selected_node()
                        .context("Select a transform stage to bypass")?,
                };
                return app.apply(BypassTarget::Node(node).toggle());
            }
            AddControlTransform => return app.begin_wrap_control(
                app.active_chain_site().context(
                    "Select a placement, launchable, or Notes node to attach a Control transform",
                )?,
                None,
            ),
            AddVelocityTransform => {
                return app.begin_wrap_velocity(app.active_chain_site().context(
                    "Select a placement, launchable, or Notes node to wrap with Velocity",
                )?)
            }
            WrapTransform => return app.wrap_active_target(),
            OpenInspect => app.open_card_overlay(OverlayCard::Inspect, 0),
            NewProject => return app.request_new_project(),
            Workflow(kind) => return app.begin_workflow(kind),
            OpenFileHub(tab) => app.open_file_hub(tab),
            SaveTakeHub => app.open_file_hub_for_take_save(),
            SaveMidiProfileHub => app.open_file_hub_for_midi_profile_save(),
            LoadMidiProfileHub => app.open_file_hub_for_midi_profile_load(),
            OpenSettings => app.open_settings_overlay(),
            SetTheme(theme) => return Ok(app.choose_theme(theme)),
            OpenHelp => app.open_help_overlay(),
            OpenAssets => app.open_card_overlay(OverlayCard::Assets, 0),
            Quit => return Ok(app.request_quit()),
            Undo => return app.apply(Action::Undo),
            Redo => return app.apply(Action::Redo),
        }
        Ok(Outcome::default())
    }
}

impl TransportCommand {
    fn execute(self, app: &mut App) -> Result<Outcome> {
        match self {
            TransportCommand::ToggleFollow => app.apply(Action::ToggleFollow),
            TransportCommand::CueBar => app.begin_cue_bar_value_input(),
            TransportCommand::LoopSection => app.loop_section_at_cursor(),
            TransportCommand::ClearLoop => app.apply(Action::ClearLoop),
            TransportCommand::CancelAllPending => app.apply(Action::CancelPending { all: true }),
            TransportCommand::CycleLaunchBoundary => {
                app.apply(TimingChange::Nudge(TimingField::Launch, 1, false))
            }
            TransportCommand::OpenCyclePicker => app.open_cycle_boundary_picker(),
            TransportCommand::ToggleEditTiming => {
                app.apply(TimingChange::Nudge(TimingField::Edits, 1, false))
            }
            TransportCommand::CycleEndRule => app.apply(Action::SetEndRule {
                rule: app.end_rule().next(),
            }),
            TransportCommand::Stop => app.apply(Action::Stop),
            TransportCommand::ToggleTakeArmed => app.apply(Action::ToggleTakeArmed),
            TransportCommand::RestartLoop => app.apply(Action::RestartLoop),
            TransportCommand::ToggleAudioRecord => app.apply(Action::ToggleAudioRecord),
            TransportCommand::OpenRecordDialog => app.open_record_dialog(),
            TransportCommand::CycleInputMonitor => app.apply(Action::CycleInputMonitor),
            TransportCommand::CueCursor { play } => app.apply(Action::CueSelection { play }),
            TransportCommand::ClearMeters => app.apply(Action::ClearMeters { rack: None }),
            TransportCommand::OpenBounceDialog => app.open_bounce_dialog(),
        }
    }
}

impl App {
    pub(super) fn set_performance_mode(&mut self, enabled: bool) -> Result<Outcome> {
        if !enabled && self.input().mode() != WorkspaceMode::Jam {
            return Ok(Outcome::default());
        }
        let mut out = self.cancel_active_preview_browser()?;
        self.dismiss_transient_modals();
        self.select_jam_mode(enabled);
        if !enabled {
            out.merge(self.release_held());
            if self.has_preview_audition() {
                out.merge(self.stop_preview_audition_silent());
            }
        }
        Ok(out)
    }
}
