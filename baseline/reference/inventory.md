# What the editor offered at `191bc75b`

The closed sets of the editor before the rebuild, listed by `baseline/inventory.py` from that commit. It says what the editor could do, by name; it does not say how any of it should behave. A set leaves this file when a type in the workspace carries it, so that the compiler asks for every member.

| Set | Members | Listed from |
|---|---|---|
| Wire actions | 202 | listed by the binary (reply to an unknown action) |
| Palette and key commands | 112 | `StudioCommand` in `crates/app/src/commands/catalog.rs` |
| Radial commands | 95 | `RadialCommand` in `crates/app/src/controller/editor/radial/mod.rs` |
| Transport commands | 19 | `TransportCommand` in `crates/app/src/commands/mod.rs` |
| Lenses | 13 | `DeckKind` in `crates/app/src/layout.rs` |
| Overlays | 15 | `ActiveOverlay` in `crates/app/src/state.rs` |
| Layout presets | 4 | `WorkspacePreset` in `crates/app/src/layout.rs` |
| Creation forms | 19 | `WorkflowKind` in `crates/app/src/drafts/plan.rs` |
| Voice modules | 11 | `ModuleKind` in `crates/core/src/rack/modules.rs` |
| Insert effects | 8 | `EffectKind` in `crates/core/src/mixer/effects.rs` |
| Material transforms | 18 | `TransformOp` in `crates/core/src/material/types.rs` |
| Primitive edits | 72 | `Edit` in `crates/core/src/material/types.rs` |
| Command-line flags | 36 | `cadence --help` |
| Control subcommands | 8 | `cadence ctl --help` |

## Wire actions (202)

`get_state`, `inspect_assets`, `inspect`, `set_arrange_view`, `select_arrangement_event`, `inspect_arrangement_event`, `select_node`, `select_lane`, `select_placement`, `select_rack`, `select_effect`, `open_local_scope`, `zone_select`, `zone_step`, `set_monitor`, `set_deck`, `pin_deck`, `stop_audition`, `stop`, `audio_panic`, `restart_loop`, `stage`, `release_live_values`, `clear_meters`, `audition`, `play`, `cue_selection`, `cue_song`, `cue_bar`, `launch`, `release`, `release_all`, `toggle_lane`, `cancel_pending`, `advance`, `jump_section`, `finish_staging`, `live_value`, `toggle_loop`, `disable_loop`, `clear_loop`, `toggle_follow`, `toggle_take_armed`, `set_lane_muted`, `set_lane_solo`, `set_rack_muted`, `set_rack_solo`, `set_loop_region`, `loop_section`, `set_follow`, `set_take_armed`, `edit`, `transaction`, `create_node`, `rename_node`, `delete_node`, `resize_node`, `set_node_bypass`, `set_note`, `set_rhythm`, `set_value`, `set_value_mode`, `vary_node`, `detach_node`, `set_variation_step`, `fork_node`, `freeze_node`, `extract_rhythm`, `extract_contour`, `wrap`, `unwrap`, `reorder_chain`, `create_lane`, `update_lane`, `placed_lane`, `place_node`, `set_exception`, `rename_lane`, `reorder_lane`, `delete_lane`, `delete_placement`, `delete_section`, `create_section`, `place_section`, `unplace_section`, `move_section_instance`, `rename_section`, `resize_section`, `set_section_key`, `set_section_harmony`, `set_section_tempo`, `set_section_time_signature`, `set_section_feel`, `set_section_value`, `set_instance_conductor`, `set_instance_value`, `set_section_node_override`, `set_instance_node_override`, `capture_section`, `detach_section`, `own_section_block`, `revert_section_block`, `silence_lane`, `update_placement`, `set_tempo`, `set_time_signature`, `set_bars`, `set_key`, `set_title`, `set_timing`, `set_song_harmony`, `set_song_feel`, `set_end_rule`, `add_launchable`, `drop_launchable`, `create_rack`, `set_rack_patch`, `rack_add_module`, `rack_remove_module`, `rack_rename_module`, `rack_set_module_bypass`, `rack_connect_cable`, `rack_disconnect_cable`, `rack_pin_control`, `rack_unpin_control`, `rack_add_modulator`, `rack_remove_modulator`, `rack_set_modulator_bypass`, `rack_set_modulator_trigger_lane`, `rack_add_mod_link`, `rack_remove_mod_link`, `load_preset`, `rename_rack`, `delete_rack`, `delete_duck`, `update_duck`, `add_effect`, `delete_effect`, `move_effect`, `set_effect_bypass`, `rename_effect`, `set_rack_output`, `set_rack_send`, `set_filter_env_source`, `add_duck`, `zone_add`, `zone_duplicate`, `zone_remove`, `zone_set_sample`, `zone_load_preset`, `zone_rename`, `zone_set_range`, `zone_set_velocity`, `zone_set_choke`, `zone_import_folder`, `rack_set_zone_muted`, `rack_set_zone_solo`, `set_sampler_region`, `set_sampler_slices`, `slice_to_rack_kit`, `process_sample`, `set_param`, `delete_modulation`, `add_modulation`, `keep_override`, `keep_range`, `set_macro`, `keep_live_value`, `keep_all_live_values`, `rename_macro`, `bind_macro`, `unbind_macro`, `clear_macro`, `undo`, `redo`, `restart_audio`, `rescan_audio`, `toggle_audio_record`, `stop_audio_record`, `cancel_audio_record`, `cycle_input_monitor`, `set_midi_profile`, `set_midi_pad_mode`, `set_midi_pickup`, `configure_audio_input`, `start_audio_record`, `reload_samples`, `reload_presets`, `reload_groove_bank`, `discard_take`, `load_groove_bank`, `save_bundle`, `save_preset`, `save`, `load`, `import_external`, `new`, `export`, `save_take`, `load_take`, `write_sample_riff_metadata`, `bounce`

## Palette and key commands (112)

`ToggleJam`, `EnterJam`, `DismissOverlay`, `LeaveJam`, `ToggleHelp`, `OpenPalette`, `PlayOrStopPreview`, `SetPlayback`, `SongProperties`, `BrowsePresets`, `BrowseFilterGrooves`, `RenameEntity`, `DeleteEntity`, `KeepLiveValue`, `KeepAllLiveValues`, `ReleaseLiveValues`, `SetSectionConductor`, `SetSongTimeSignature`, `SetSectionTimeSignature`, `SetNoteSubStepOffset`, `PinValue`, `SetPlacementContext`, `AddEffect`, `OpenDefaultScale`, `CycleTopBarMeter`, `ToggleArrangeLaneMeters`, `JumpSection`, `LoopSection`, `PlaceSection`, `UnplaceSection`, `CaptureSection`, `DetachSection`, `OwnSectionBlock`, `RevertSectionBlock`, `SilenceLaneAtCursor`, `ToggleFoldSharedLanes`, `ExtractRhythm`, `ExtractContour`, `OpenSection`, `OpenNode`, `OpenPlacement`, `OpenMacro`, `SetRackTab`, `SetGraphMode`, `SetDevicesTab`, `OpenRack`, `OpenEffect`, `OpenLane`, `InspectLane`, `ReplacePlacement`, `OpenSaveAs`, `SaveConfig`, `SaveActive`, `Cut`, `Copy`, `Paste`, `PasteInPlace`, `SelectAllContext`, `ReviewStage`, `Transport`, `ToggleForm`, `QuickAddLane`, `MidiLearn`, `ToggleMidiRecord`, `ReloadPresets`, `ReloadSamples`, `BrowseSamples`, `Sample`, `Workflow`, `DiscardTake`, `ToggleLoop`, `CreateNode`, `DeriveNode`, `WrapTransform`, `AddControlTransform`, `AddVelocityTransform`, `ToggleTransformBypass`, `VaryNode`, `DetachNode`, `RenameNode`, `RenameLane`, `RenameEffect`, `ForkFilterGroove`, `SaveFilterGroove`, `GoDeck`, `GoDevices`, `AudioPanic`, `RestartAudio`, `RescanAudio`, `ToggleOutputMonitor`, `LayoutPreset`, `ToggleZoom`, `ZoomViewIn`, `ZoomViewOut`, `ZoomViewReset`, `NewProject`, `FileHub`, `KeepFocusedOverride`, `KeepAllOverrides`, `ReleaseFocusedLane`, `ReleaseAllLanes`, `ForkNode`, `FreezeNode`, `DeleteNode`, `OpenInspect`, `OpenSettings`, `SetTheme`, `OpenHelp`, `OpenAssets`, `Quit`, `Undo`, `Redo`

## Radial commands (95)

`Studio`, `ToggleBypass`, `ToggleMute`, `ToggleSolo`, `OpenArrangePlacement`, `WrapPlacement`, `OpenWrapPlacementForm`, `ForkPlacement`, `OwnSectionBlock`, `ClearPlacementExceptions`, `DuplicatePlacement`, `BounceLane`, `WrapChainStage`, `UnwrapChainStage`, `CreateAndPlacePatternOnLane`, `PlaceExistingOnLane`, `AuditionLane`, `EditSection`, `AppendSectionPass`, `CreateRootMaterial`, `QuantizePatternNotes`, `PlaceMaterialOnSelectedLane`, `AddMaterialToLaunch`, `EditNodeDefinition`, `PatternTransform`, `DerivePattern`, `ForkNode`, `AuditionNode`, `TogglePatternGhosts`, `PatternVoicing`, `PatternStackVoice`, `PatternTonnetz`, `PatternTieMerge`, `PatternTupletSplit`, `PatternNoteTweak`, `InsertPatternNote`, `DeletePatternNote`, `ToggleRhythmStep`, `ClearRhythmStep`, `NewEuclideanNode`, `SetNodeValueMode`, `DeleteValuePoint`, `AssignValueToParam`, `InspectNode`, `RackAddModule`, `RackTogglePinModule`, `AuditionRack`, `RackAddZone`, `RackOpenWaveform`, `RouteRack`, `ForkGroove`, `MoveEffect`, `MoveEffectRack`, `ShowModLinks`, `AddRackModulator`, `CycleRackModulatorTriggerLane`, `AddRackModLink`, `FocusRackChain`, `AddBusRack`, `AddDuck`, `CreateSend`, `ClearRackMeters`, `BankOpenPattern`, `BankAudition`, `MacroAddBinding`, `ClearMacro`, `InvertMacroBinding`, `ToggleRackPin`, `MidiLearnParam`, `BindParamToMacro`, `AttachModulation`, `UnlinkAllModulations`, `ResetParamDefault`, `ExactParamInput`, `EnterJam`, `OpenLinksMenu`, `FollowSource`, `NavigateEdge`, `WindowCycleFocus`, `WindowTogglePin`, `WindowCloseDeck`, `WindowOnlyDeck`, `WindowFocusDir`, `SetArrangeView`, `TogglePhraseBloom`, `TogglePatternEditScope`, `FinishStaging`, `SetValueInterpolation`, `ResetDeckZoom`, `SetTileKind`, `AddTileKind`, `BranchPattern`, `ClearPattern`, `ClearPatternPitchRow`, `KeepTakeSelection`

## Transport commands (19)

`ToggleFollow`, `CueBar`, `LoopSection`, `ClearLoop`, `CancelAllPending`, `CycleLaunchBoundary`, `OpenCyclePicker`, `ToggleEditTiming`, `CycleEndRule`, `Stop`, `ToggleTakeArmed`, `SetTakeArmed`, `RestartLoop`, `ToggleAudioRecord`, `OpenRecordDialog`, `CycleInputMonitor`, `CueCursor`, `ClearMeters`, `OpenBounceDialog`

## Lenses (13)

`Arrange`, `Bank`, `Pattern`, `Orbit`, `Sample`, `Mixer`, `Output`, `Take`, `Graph`, `Midi`, `Macros`, `Rack`, `Effect`

## Overlays (15)

`Confirm`, `ValueInput`, `Radial`, `Picker`, `Properties`, `Browser`, `PresetBrowser`, `GrooveBrowser`, `SongProperties`, `Palette`, `FileHub`, `Search`, `ArrangementInspect`, `Card`, `Settings`

## Layout presets (4)

`Compose`, `SoundDesign`, `Mix`, `SongMap`

## Creation forms (19)

`Rack`, `Lane`, `EditLaunchable`, `FreezeNode`, `Place`, `PlacedLane`, `Section`, `EditSection`, `BusRack`, `Effect`, `Send`, `Duck`, `EditDuck`, `Modulation`, `EditModulation`, `ZoneImportFolder`, `SavePreset`, `Bounce`, `Record`

## Voice modules (11)

`Vco`, `Sampler`, `Noise`, `Env`, `Lfo`, `Filter`, `Vca`, `Drive`, `LoFi`, `Resonator`, `Out`

## Insert effects (8)

`Delay`, `Reverb`, `Eq`, `Chorus`, `Drive`, `Filter`, `Compressor`, `Limiter`

## Material transforms (18)

`Follow`, `Mask`, `Transpose`, `Velocity`, `Shape`, `Control`, `NotesFromValues`, `TimeScale`, `Swing`, `Ratchet`, `Shift`, `Reverse`, `Chance`, `Every`, `Arp`, `RangeFold`, `Concat`, `Stack`

## Primitive edits (72)

`InsertStage`, `PutNode`, `RemoveNode`, `RenameNode`, `SetNote`, `SetRhythm`, `SetValue`, `ResizeNode`, `ForkNode`, `FreezeNode`, `SetVariationStep`, `SetNodeBypass`, `CreateRack`, `UpdateRackMeta`, `UpdateRackVoice`, `ReplaceRackVoice`, `AddRackZone`, `RemoveRackZone`, `ReorderRackZone`, `AddRackModule`, `RemoveRackModule`, `RenameRackModule`, `SetRackModuleBypass`, `SetRackZoneMuted`, `SetRackZoneSolo`, `ConnectCable`, `DisconnectCable`, `PinPanelControl`, `UnpinPanelControl`, `RemoveRack`, `PutLane`, `RemoveLane`, `ReorderLane`, `AddLaunchable`, `DropLaunchable`, `PutPlacement`, `RemovePlacement`, `SetException`, `PutSection`, `RemoveSection`, `PutInstance`, `RemoveInstance`, `SetSectionValue`, `SetInstanceValue`, `SetSectionNodeOverride`, `SetInstanceNodeOverride`, `AddEffect`, `RemoveEffect`, `MoveEffect`, `UpdateEffect`, `AddRackModulator`, `RemoveRackModulator`, `UpdateRackModulator`, `AddRackModLink`, `RemoveRackModLink`, `SetParam`, `PutModulation`, `RemoveModulation`, `PutDuck`, `RemoveDuck`, `SetTempo`, `SetTimeSignature`, `SetKey`, `SetHarmony`, `SetFeel`, `SetEndRule`, `SetBars`, `RenameProject`, `SetLiveTiming`, `SetMacroValue`, `PutMacro`, `RemoveMacro`

## Command-line flags (36)

`--audio-device`, `--bars`, `--buffer-size`, `--check`, `--ctl`, `--empty`, `--help`, `--import`, `--key-script`, `--kit-name`, `--list-midi`, `--midi-in`, `--midi-out`, `--out-preset`, `--out-samples`, `--out-synth-preset`, `--out-voices-dir`, `--output`, `--preset-dir`, `--project`, `--recover`, `--render`, `--render-kit`, `--render-report`, `--sample-dir`, `--sample-rate`, `--sample-roots-only`, `--script`, `--session-dir`, `--silent`, `--stdio`, `--stems`, `--take`, `--take-tail-bars`, `--version`, `--write-demo`

## Control subcommands (8)

`state`, `meters`, `action`, `keys`, `pointer`, `screenshot`, `listen`, `help`
