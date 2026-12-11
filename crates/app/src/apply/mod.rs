//! Action dispatch and shared preset I/O helpers.
use crate::*;

mod material;
mod mixer;
mod rack;
mod session;
mod transport;

#[cfg(test)]
mod tests;

/// Single point of truth for resolving an explicit preset file path directly or relative to `asset_base`.
pub(crate) fn resolve_preset_file_path_with(
    io: &dyn HostIo,
    asset_base: &Path,
    raw: &str,
) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let direct = PathBuf::from(trimmed);
    if io.is_file(&direct) {
        return Some(direct);
    }
    if direct.is_relative() {
        let rel = asset_base.join(&direct);
        if io.is_file(&rel) {
            return Some(rel);
        }
    }
    None
}

/// Single point of truth for bounded loading and parsing of an external [`InstrumentPreset`] via [`HostIo`].
pub(crate) fn load_preset_via_io(io: &dyn HostIo, path: &Path) -> Result<InstrumentPreset> {
    let bytes = io.read_bounded(path, cadence_core::presets::MAX_PRESET_BYTES)?;
    InstrumentPreset::from_json_bytes(&bytes)
}

impl App {
    pub fn apply(&mut self, action: Action) -> Result<Outcome> {
        let res = self.apply_inner(action);
        self.sync_viewports();
        res
    }

    fn apply_inner(&mut self, action: Action) -> Result<Outcome> {
        match action {
            Action::GetState => Ok(Outcome::default()),
            Action::SetArrangeView { view } => self.set_arrange_view(view),
            Action::SelectArrangementEvent { event } => self.select_arrangement_event(event),
            Action::InspectArrangementEvent { event } => {
                self.apply_inspect_arrangement_event(event)
            }
            Action::InspectAssets => Ok(self.apply_inspect_assets()),
            Action::ReloadSamples => Ok(self.apply_reload_samples()),
            Action::ReloadPresets => Ok(self.apply_reload_presets()),
            Action::LoadGrooveBank { path } => self.load_filter_groove_bank_from_path(&path),
            Action::ReloadGrooveBank => self.reload_filter_groove_bank(),
            Action::SaveBundle { dir } => self.apply_save_bundle(dir),
            Action::SavePreset { instrument, path } => self.apply_save_preset(instrument, path),
            Action::Inspect { node } => Ok(Outcome {
                inspection: Some(self.inspect(node)),
                ..Outcome::default()
            }),
            Action::SelectNode { node } => {
                self.select_node(node)?;
                Ok(Outcome::default())
            }
            Action::SelectLane { lane } => {
                self.open_lane(lane)?;
                Ok(Outcome::default())
            }
            Action::SelectPlacement { placement } => {
                self.select_placement(placement)?;
                Ok(Outcome::default())
            }
            Action::SelectInstrument { instrument } => {
                self.open_instrument(instrument)?;
                Ok(Outcome::default())
            }
            Action::SelectChannel { channel } => {
                self.open_channel(channel)?;
                Ok(Outcome::default())
            }
            Action::SelectEffect { device } => {
                self.open_effect(device)?;
                Ok(Outcome::default())
            }
            Action::Edit { edit } => {
                let label = self.describe_edit(&edit);
                self.commit(vec![edit], label)
            }
            Action::Transaction { edits } => {
                self.commit(edits, "Committed musical transaction".into())
            }
            Action::CreateNode { name, body } => self.apply_create_node(name, body),
            Action::RenameNode { node, name } => self.apply_rename_node(node, name),
            Action::DeleteNode { node } => self.delete_node_safe(node),
            Action::ResizeNode { node, length } => self.apply_resize_node(node, length),
            Action::SetNodeBypass { node, bypassed } => self.apply_set_node_bypass(node, bypassed),
            Action::SetNote { node, step, events } => self.apply_set_note(node, step, events),
            Action::SetRhythm { node, step, active } => self.apply_set_rhythm(node, step, active),
            Action::SetValue { node, step, value } => self.apply_set_value(node, step, value),
            Action::SetValueMode { node, mode } => self.set_value_mode(node, Some(mode)),
            Action::VaryNode { base, name } => self.apply_vary_node(base, name),
            Action::DetachNode { node, name } => self.apply_detach_node(node, name),
            Action::SetVariationStep { node, step, events } => {
                self.apply_set_variation_step(node, step, events)
            }
            Action::ForkNode { source, name } => self.apply_fork_node(source, name),
            Action::FreezeNode {
                source,
                name,
                start,
                length,
            } => self.apply_freeze_node(source, name, start, length),
            Action::ExtractRhythm { source, name } => self.apply_extract_rhythm(source, name),
            Action::ExtractContour { source, name } => self.apply_extract_contour(source, name),
            Action::Wrap {
                site,
                transform,
                side,
                name,
            } => self.apply_wrap(site, transform, side, name),
            Action::Unwrap { site, stage } => self.apply_unwrap(site, stage),
            Action::ReorderChain {
                site,
                stage,
                direction,
            } => self.apply_reorder_chain(site, stage, direction),
            Action::CreateInstrument {
                name,
                sound,
                channel,
            } => {
                let rack = self.materialize_sound_choice(&sound, false)?;
                self.create_instrument(name, rack, channel)
            }
            Action::CreateLane { name, instrument } => self.apply_create_lane(name, instrument),
            Action::UpdateLane {
                lane,
                instrument,
                voice,
            } => self.apply_update_lane(lane, instrument, voice),
            Action::PlacedLane {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => self.apply_placed_lane(material::PlacedLaneSpec {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            }),
            Action::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => self.apply_place_node(material::PlaceNodeSpec {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            }),
            Action::SetException {
                placement,
                step,
                events,
            } => self.apply_set_exception(placement, step, events),
            Action::SetParam { address, value } => {
                let label = self.describe_param(address, value);
                self.commit_param(address, value, label, false)
            }
            Action::SetRack { instrument, rack } => self.commit(
                vec![Edit::UpdateRackPatch {
                    id: instrument,
                    rack,
                }],
                "Updated Rack patch".into(),
            ),
            Action::RackAddModule {
                instrument,
                zone,
                kind,
                name,
            } => self.apply_rack_add_module(instrument, zone, kind, name),
            Action::RackRemoveModule {
                instrument,
                zone,
                module,
            } => self.apply_rack_remove_module(instrument, zone, module),
            Action::RackRenameModule {
                instrument,
                zone,
                module,
                name,
            } => self.apply_rack_rename_module(instrument, zone, module, name),
            Action::RackSetModuleBypass {
                instrument,
                zone,
                module,
                bypassed,
            } => self.apply_rack_set_module_bypass(instrument, zone, module, bypassed),
            Action::RackSetZoneMuted {
                instrument,
                zone,
                muted,
            } => self.apply_rack_set_zone_muted(instrument, zone, muted),
            Action::RackSetZoneSolo {
                instrument,
                zone,
                solo,
            } => self.apply_rack_set_zone_solo(instrument, zone, solo),
            Action::RackConnectCable {
                instrument,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => self.apply_rack_connect_cable(
                instrument,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            ),
            Action::RackDisconnectCable {
                instrument,
                zone,
                cable,
            } => self.apply_rack_disconnect_cable(instrument, zone, cable),
            Action::RackPinControl { instrument, pin } => {
                self.apply_rack_pin_control(instrument, pin)
            }
            Action::RackUnpinControl { instrument, index } => {
                self.apply_rack_unpin_control(instrument, index)
            }
            Action::LoadPreset { instrument, preset } => {
                self.load_instrument_preset(instrument, &preset)
            }
            Action::RenameInstrument { instrument, name } => {
                self.apply_rename_instrument(instrument, name)
            }
            Action::RenameLane { lane, name } => self.apply_rename_lane(lane, name),
            Action::ReorderLane { lane, target_index } => {
                self.apply_reorder_lane(lane, target_index)
            }
            Action::DeleteInstrument { instrument } => self.apply_delete_instrument(instrument),
            Action::DeleteLane { lane } => self.delete_lane_safe(lane),
            Action::DeletePlacement { placement } => self.apply_delete_placement(placement),
            Action::DeleteSection { section } => self.delete_section_confirmed(section),
            Action::DeleteModulation { modulation } => self.apply_delete_modulation(modulation),
            Action::DeleteDuck { duck } => self.apply_delete_duck(duck),
            Action::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => self.apply_update_duck(duck, name, source_lane, target, depth, recovery_ms),
            Action::CreateChannel { name, kind } => self.apply_create_channel(name, kind),
            Action::RenameChannel { channel, name } => self.apply_rename_channel(channel, name),
            Action::DeleteChannel { channel } => self.delete_channel_safe(channel),
            Action::AddEffect { channel, kind } => self.apply_add_effect(channel, kind),
            Action::DeleteEffect { device } => self.apply_delete_effect(device),
            Action::MoveEffect {
                device,
                channel,
                position,
            } => self.apply_move_effect(device, channel, position),
            Action::SetEffectBypass { device, bypassed } => {
                self.apply_set_effect_bypass(device, bypassed)
            }
            Action::RenameEffect { device, name } => self.apply_rename_effect(device, name),
            Action::RouteInstrument {
                instrument,
                channel,
            } => self.apply_route_instrument(instrument, channel),
            Action::SetLaneMuted { lane, muted } => self.set_lane_flags(lane, Some(muted), None),
            Action::SetLaneSolo { lane, solo } => self.set_lane_flags(lane, None, Some(solo)),
            Action::SetChannelMuted { channel, muted } => {
                self.set_channel_flags(channel, Some(muted), None)
            }
            Action::SetChannelSolo { channel, solo } => {
                ensure!(channel != ChannelRef::Master, "Master cannot be soloed");
                self.set_channel_flags(channel, None, Some(solo))
            }
            Action::AddLaunchable { lane, entry } => self.add_launchable(lane, entry),
            Action::DropLaunchable { lane, node } => self.drop_launchable(lane, node),
            Action::Launch { lane, entry, at } => self.launch(lane, entry, at),
            Action::Release { lane, at } => self.release_lane(lane, at),
            Action::ReleaseAll { at } => self.release_all(at),
            Action::ToggleLane { lane, at } => self.toggle_lane(lane, at),
            Action::CancelPending { all } => self.cancel_pending(all),
            Action::Advance { steps } => Ok(self.advance(steps)),
            Action::SetTakeArmed { armed } => self.set_take_armed(armed),
            Action::ToggleTakeArmed => self.set_take_armed(!self.takes.armed),
            Action::DiscardTake => self.discard_take_action(),
            Action::SaveTake { path } => self.save_take_action(path),
            Action::LoadTake { path } => self.load_take_action(path),
            Action::KeepOverride { lane } => match lane {
                Some(lane) => self.keep_override(lane),
                None => self.keep_all_overrides(),
            },
            Action::JumpSection { section, at } => self.apply_jump_section(section, at),
            Action::KeepRange { start_bar, end_bar } => self.keep_take_range(start_bar, end_bar),
            Action::Stage => self.start_staging(),
            Action::FinishStaging { choice } => self.finish_staging(choice),
            Action::SetChannelOutput { channel, output } => {
                self.apply_set_channel_output(channel, output)
            }
            Action::SetChannelSend {
                channel,
                target,
                amount,
            } => self.apply_set_channel_send(channel, target, amount),
            Action::CreateSection {
                name,
                start_step,
                length_steps,
            } => self.apply_create_section(name, start_step, length_steps),
            Action::PlaceSection {
                section,
                start_step,
            } => self.apply_place_section(section, start_step),
            Action::UnplaceSection { instance } => self.apply_unplace_section(instance),
            Action::MoveSectionInstance {
                instance,
                start_step,
            } => self.apply_move_section_instance(instance, start_step),
            Action::RenameSection { section, name } => self.apply_rename_section(section, name),
            Action::ResizeSection {
                section,
                length_steps,
            } => self.apply_resize_section(section, length_steps),
            Action::SetSectionKey { section, key } => self.apply_set_section_key(section, key),
            Action::SetSectionHarmony { section, harmony } => {
                self.apply_set_section_harmony(section, harmony)
            }
            Action::SetSectionTempo { section, bpm } => self.apply_set_section_tempo(section, bpm),
            Action::SetSectionTimeSignature {
                section,
                time_signature,
            } => self.apply_set_section_time_signature(section, time_signature),
            Action::SetSectionFeel { section, amount } => {
                self.apply_set_section_feel(section, amount)
            }
            Action::SetSectionValue {
                section,
                address,
                value,
            } => self.apply_set_section_value(section, address, value),
            Action::SetInstanceConductor {
                instance,
                conductor,
            } => self.apply_set_instance_conductor(instance, conductor),
            Action::SetInstanceValue {
                instance,
                address,
                value,
            } => self.apply_set_instance_value(instance, address, value),
            Action::CaptureSection { section, at_step } => self.capture_section(section, at_step),
            Action::DetachSection { section, at_step } => self.detach_section(section, at_step),
            Action::OwnSectionBlock { placement } => self.own_section_block(placement),
            Action::RevertSectionBlock { placement } => self.revert_section_block(placement),
            Action::OpenLocalScope { placement } => self.apply_open_local_scope(placement),
            Action::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => self.apply_silence_lane(lane, start_step, length_steps, section, instance),
            Action::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => self.apply_update_placement(material::UpdatePlacementSpec {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            }),
            Action::SetTempo { bpm } => self.apply_set_tempo(bpm),
            Action::SetTimeSignature { time_signature } => {
                self.apply_set_time_signature(time_signature)
            }
            Action::SetBars { bars } => self.apply_set_bars(bars),
            Action::SetKey { root_midi, scale } => self.apply_set_key(root_midi, scale),
            Action::SetTitle { title } => self.apply_set_title(title),
            Action::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => self.apply_set_timing(launch, edits, late_tolerance_steps),
            Action::SetFilterEnvSource { device, node } => {
                self.apply_set_filter_env_source(device, node)
            }
            Action::SetSongHarmony { node } => self.set_song_harmony(node),
            Action::SetSongFeel { amount } => self.set_song_feel(amount, false),
            Action::SetEndRule { rule } => self.set_end_rule(rule),
            Action::ToggleLoop => self.toggle_song_loop(),
            Action::DisableLoop => self.disable_loop(),
            Action::ClearLoop => self.clear_loop_region(),
            Action::SetLoopRegion {
                start_step,
                length_steps,
            } => {
                ensure!(length_steps > 0, "A loop is at least 1 bar long");
                self.activate_loop((start_step, start_step.saturating_add(length_steps)))
            }
            Action::LoopSection { section } => self.apply_loop_section(section),
            Action::AddModulation { name, target, node } => {
                self.apply_add_modulation(name, target, node)
            }
            Action::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => self.apply_add_duck(name, source_lane, target, depth, recovery_ms),
            Action::ClearMeters { channel } => {
                self.status = match channel {
                    Some(ch) => format!("Cleared peak/clip hold on {}", self.channel_name(ch)),
                    None => "Cleared all peak/clip holds".into(),
                };
                Ok(Outcome {
                    clear_mixer_meters: Some(channel),
                    ..Outcome::default()
                })
            }
            Action::Play { playing } => self.apply_play(playing),
            Action::Stop => self.apply_stop(),
            Action::AudioPanic => self.apply_audio_panic(),
            Action::RestartAudio => self.apply_restart_audio(),
            Action::RescanAudio => self.apply_rescan_audio(),
            Action::RestartLoop => self.apply_restart_loop(),
            Action::CueSelection { play } => self.cue_song(self.arrange_ui.step as usize, play),
            Action::CueSong { step, play } => self.cue_song(step, play),
            Action::SetDeck { visible } => {
                self.set_deck_visible(visible)?;
                Ok(Outcome::default())
            }
            Action::PinDeck { pinned } => {
                self.pin_deck(pinned)?;
                Ok(Outcome::default())
            }
            Action::SetMonitor { visible } => {
                self.set_output_visible(visible);
                self.status = format!("Output scope {}", if visible { "shown" } else { "hidden" });
                Ok(Outcome::default())
            }
            Action::SetFollow { enabled } => {
                self.follow.set_enabled(enabled);
                self.describe_follow();
                Ok(Outcome::default())
            }
            Action::ToggleFollow => {
                self.follow.toggle();
                self.describe_follow();
                Ok(Outcome::default())
            }
            Action::CueBar { bar } => self.apply_cue_bar(bar),
            Action::Audition { node, length } => self.start_audition(node, length),
            Action::StopAudition => self.stop_audition(),
            Action::Undo => self.step_history(HistoryStep::Undo),
            Action::Redo => self.step_history(HistoryStep::Redo),
            Action::Save { path } => self.apply_save(path),
            Action::Load { path } => self.apply_load(path),
            Action::ImportExternal { path } => self.apply_import_external(path),
            Action::New { title } => self.apply_new(title),
            Action::Export { path, bars } => self.apply_export(path, bars),
            Action::ZoneSelect { instrument, zone } => self.apply_zone_select(instrument, &zone),
            Action::ZoneStep { instrument, delta } => self.apply_zone_step(instrument, delta),
            Action::ZoneAdd {
                instrument,
                name,
                midi,
                sample_path,
            } => self.apply_zone_add(instrument, name, midi, sample_path),
            Action::ZoneDuplicate { instrument, name } => {
                self.apply_zone_duplicate(instrument, name)
            }
            Action::ZoneRemove { instrument } => self.apply_zone_remove(instrument),
            Action::ZoneSetSample { instrument, path } => {
                self.apply_zone_set_sample(instrument, path)
            }
            Action::ZoneLoadPreset { instrument, preset } => {
                self.apply_zone_load_preset(instrument, &preset)
            }
            Action::ZoneRename { instrument, name } => self.apply_zone_rename(instrument, name),
            Action::ZoneSetRange {
                instrument,
                low_midi,
                high_midi,
                root_midi,
            } => self.apply_zone_set_range(instrument, low_midi, high_midi, root_midi),
            Action::ZoneSetVelocity {
                instrument,
                low_vel,
                high_vel,
            } => self.apply_zone_set_velocity(instrument, low_vel, high_vel),
            Action::ZoneSetChoke {
                instrument,
                choke_group,
            } => self.apply_zone_set_choke(instrument, choke_group),
            Action::ZoneImportFolder { instrument, folder } => {
                self.apply_zone_import_folder(instrument, folder)
            }
            Action::SetSamplerRegion {
                instrument,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode,
                loop_start,
                loop_end,
                loop_xfade_ms,
            } => self.apply_set_sampler_region(
                instrument,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode,
                loop_start,
                loop_end,
                loop_xfade_ms,
            ),
            Action::SetSamplerSlices {
                instrument,
                zone,
                module,
                slices,
            } => self.apply_set_sampler_slices(instrument, zone, module, slices),
            Action::SliceToRackKit {
                instrument,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => self.apply_slice_to_rack_kit(
                instrument,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            ),
            Action::WriteSampleRiffMetadata {
                instrument,
                zone,
                module,
            } => self.apply_write_sample_riff_metadata(instrument, zone, module),
            Action::ProcessSample {
                instrument,
                zone,
                module,
                edit,
            } => self.apply_process_sample(instrument, zone, module, edit),
            Action::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => self.prepare_bounce(scope, name, create_lane, target),
            Action::ToggleAudioRecord => self.toggle_audio_recording(),
            Action::StartAudioRecord {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            } => self.start_audio_recording(StartRecordingOpts {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            }),
            Action::StopAudioRecord => self.stop_audio_recording(),
            Action::CancelAudioRecord => self.cancel_audio_recording(),
            Action::CycleInputMonitor => self.cycle_input_monitor(),
            Action::SetMidiProfile { profile } => self.apply_set_midi_profile(profile),
            Action::SetMidiPadMode { mode } => Ok(self.set_midi_pad_mode_choice(mode)),
            Action::SetMidiPickup { enabled } => Ok(self.set_midi_pickup_choice(enabled)),
            Action::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => self.apply_configure_audio_input(device, mode, latency_ms, monitor),
            Action::SetMacro { index, value } => self.apply_set_macro(index, value),
            Action::LiveValue { target, value } => self.apply_live_value(target, value),
            Action::ReleaseLiveValues => self.release_live_values(),
            Action::KeepLiveValue { target, flatten } => self.keep_live_value(target, flatten),
            Action::KeepAllLiveValues { flatten } => self.keep_all_live_values(flatten),
            Action::RenameMacro { index, name } => self.apply_rename_macro(index, name),
            Action::BindMacro {
                index,
                target,
                min,
                max,
            } => self.apply_bind_macro(index, target, min, max),
            Action::UnbindMacro { index, binding } => self.apply_unbind_macro(index, binding),
            Action::ClearMacro { index } => self.apply_clear_macro(index),
        }
    }
}
