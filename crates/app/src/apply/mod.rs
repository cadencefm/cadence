//! Action dispatch and shared preset I/O helpers.
use crate::removal::Removal;
use crate::saving::{AfterSave, Consent, Save};
use crate::*;

mod material;
mod mixer;
mod rack;
mod session;
mod transport;

pub(crate) use material::{push_modulation, UpdatePlacementSpec};
pub(crate) use mixer::push_rack_send;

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

/// Single point of truth for bounded loading and parsing of an external [`RackPreset`] via [`HostIo`].
pub(crate) fn load_preset_via_io(io: &dyn HostIo, path: &Path) -> Result<RackPreset> {
    io.load_preset(path)
}

impl App {
    pub fn apply(&mut self, action: Action) -> Result<Outcome> {
        let query = matches!(
            action,
            Action::GetState
                | Action::Inspect { .. }
                | Action::InspectAssets
                | Action::InspectArrangementEvent { .. }
        );
        // A following edit or save may address the requested destination
        // while the current song still owns the session.
        ensure!(
            query
                || matches!(
                    action,
                    Action::Stop | Action::PauseAndFade | Action::AudioPanic
                )
                || !self.project_replacement_pending(),
            "Resolve the pending project replacement before sending another action"
        );
        // External edits can read a whole Rack to build an Edit. End audition
        // before resolving those targets so the replacement never enters history.
        let preview = if !query
            && self.has_preview_browser()
            && !matches!(
                action,
                Action::Play { .. }
                    | Action::Stop
                    | Action::PauseAndFade
                    | Action::AudioPanic
                    | Action::Advance { .. }
                    | Action::CueBar { .. }
                    | Action::CueSong { .. }
                    | Action::CueSelection { .. }
                    | Action::SetLaneMuted { .. }
                    | Action::SetLaneSolo { .. }
                    | Action::SetRackMuted { .. }
                    | Action::SetRackSolo { .. }
                    | Action::ClearMeters { .. }
                    | Action::SetFollow { .. }
                    | Action::ToggleFollow
            ) {
            Some(self.cancel_active_preview_browser()?)
        } else {
            None
        };
        let res = self.apply_inner(action);
        self.sync_viewports();
        match preview {
            Some(mut before) => {
                before.merge(res?);
                Ok(before)
            }
            None => res,
        }
    }

    fn commit_edit_by_id(&mut self, edit: Edit) -> Result<Outcome> {
        let label = self.describe_edit(&edit);
        self.commit_by_id(vec![edit], label)
    }

    pub(crate) fn commit_transaction(&mut self, edits: Vec<Edit>) -> Result<Outcome> {
        self.commit_by_id(edits, "Committed musical transaction".into())
    }

    pub(crate) fn set_param(&mut self, address: ParamRef, value: f32) -> Result<Outcome> {
        let label = self.describe_param(address, value);
        self.commit_param(address, value, label, false)
    }

    pub(crate) fn set_lane_muted(&mut self, lane: Id, muted: bool) -> Result<Outcome> {
        self.set_lane_flags(lane, Some(muted), None)
    }

    pub(crate) fn set_lane_solo(&mut self, lane: Id, solo: bool) -> Result<Outcome> {
        self.set_lane_flags(lane, None, Some(solo))
    }

    pub(crate) fn set_rack_muted(&mut self, rack: RackRef, muted: bool) -> Result<Outcome> {
        self.set_rack_flags(rack, Some(muted), None)
    }

    pub(crate) fn set_rack_solo(&mut self, rack: RackRef, solo: bool) -> Result<Outcome> {
        ensure!(rack != RackRef::Master, "Master cannot be soloed");
        self.set_rack_flags(rack, None, Some(solo))
    }

    pub(crate) fn clear_meters(&mut self, rack: Option<RackRef>) -> Outcome {
        self.set_status(match rack {
            Some(r) => format!("Cleared peak/clip hold on {}", self.rack_name(r)),
            None => "Cleared all peak/clip holds".into(),
        });
        Outcome {
            clear_mixer_meters: Some(rack),
            ..Outcome::default()
        }
    }

    pub(crate) fn set_monitor_visible(&mut self, visible: bool) -> Result<Outcome> {
        self.set_output_visible(visible)?;
        self.set_status(format!(
            "Output monitor {}",
            if visible { "shown" } else { "hidden" }
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn set_follow_enabled(&mut self, enabled: bool) -> Outcome {
        self.session_mut().enable_follow(enabled);
        self.describe_follow();
        Outcome::default()
    }

    pub(crate) fn toggle_follow(&mut self) -> Outcome {
        self.session_mut().toggle_follow();
        self.describe_follow();
        Outcome::default()
    }

    pub(crate) fn toggle_take_armed(&mut self) -> Result<Outcome> {
        self.set_take_armed(!self.session().takes().armed)
    }

    pub(crate) fn undo(&mut self) -> Result<Outcome> {
        self.showing_chosen_note(|app| app.step_history(HistoryStep::Undo))
    }

    pub(crate) fn redo(&mut self) -> Result<Outcome> {
        self.showing_chosen_note(|app| app.step_history(HistoryStep::Redo))
    }

    pub(crate) fn cue_selection(&mut self, play: bool) -> Result<Outcome> {
        self.cue_song(self.workspace().arrange().step as usize, play)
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
            Action::SaveBundle { to } => {
                self.save(Save::Bundle(to.path().into()), Consent::from_script(&to))
            }
            Action::SavePreset { rack, to } => {
                let then = saving::AfterSave::Stay;
                let preset = self.rack_preset(rack, None, None, to.path().into(), then)?;
                self.save(preset, Consent::from_script(&to))
            }
            Action::Inspect { node } => Ok(Outcome {
                inspection: Some(InspectionReport::Node(Box::new(self.inspect(node)))),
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
            Action::SelectRack { rack } => {
                self.open_rack(rack)?;
                Ok(Outcome::default())
            }
            Action::SelectEffect { device } => {
                self.open_effect(device)?;
                Ok(Outcome::default())
            }
            Action::Edit { edit } => self.commit_edit_by_id(edit),
            Action::Transaction { edits } => self.commit_transaction(edits),
            Action::CreateNode { name, body } => self.apply_create_node(name, body, None),
            Action::RenameNode { node, name } => self.apply_rename_node(node, name),
            Action::DeleteNode { node } => self.remove(Removal::Node(node)),
            Action::ResizeNode { node, length } => self.apply_resize_node(node, length),
            Action::SetNodeBypass { node, bypassed } => {
                self.commit_edit_by_id(Edit::SetNodeBypass { node, bypassed })
            }
            Action::SetParam {
                address: address @ ParamRef::Node { .. },
                value,
            } => self.commit_edit_by_id(Edit::SetParam { address, value }),
            Action::SetNote { node, step, events } => self.apply_set_note(node, step, events),
            Action::SetRhythm { node, step, active } => self.apply_set_rhythm(node, step, active),
            Action::SetValue { node, step, value } => self.apply_set_value(node, step, value),
            Action::SetValueMode { node, mode } => {
                let (edit, label) =
                    value_editor::plan_value_mode(self.project(), node, Some(mode))?;
                self.commit_by_id(vec![edit], label)
            }
            Action::VaryNode { base, name } => self.apply_vary_node(base, name),
            Action::DetachNode { node, name } => self.apply_detach_node(node, name),
            Action::SetVariationStep { node, step, events } => {
                self.apply_set_variation_step(node, step, events)
            }
            Action::ForkNode { source, name } => self.apply_fork_node(source, name, None),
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
            Action::CreateRack { name, role, sound } => self.apply_create_rack(name, role, sound),
            Action::CreateLane { name, rack } => self.apply_create_lane(name, rack),
            Action::UpdateLane { lane, rack, voice } => self.apply_update_lane(lane, rack, voice),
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
            Action::SetParam { address, value } => self.set_param(address, value),
            Action::SetRackPatch { rack, patch } => self.commit(
                vec![Edit::ReplaceRackVoice {
                    id: rack,
                    voice: patch,
                }],
                "Updated Rack patch".into(),
            ),
            Action::RackAddModule {
                rack,
                zone,
                kind,
                name,
            } => self.apply_rack_add_module(rack, zone, kind, name),
            Action::RackRemoveModule { rack, zone, module } => {
                self.apply_rack_remove_module(rack, zone, module)
            }
            Action::RackRenameModule {
                rack,
                zone,
                module,
                name,
            } => self.apply_rack_rename_module(rack, zone, module, name),
            Action::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => self.apply_rack_set_module_bypass(rack, zone, module, bypassed),
            Action::RackSetZoneMuted { rack, zone, muted } => {
                self.apply_rack_set_zone_muted(rack, zone, muted)
            }
            Action::RackSetZoneSolo { rack, zone, solo } => {
                self.apply_rack_set_zone_solo(rack, zone, solo)
            }
            Action::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => self.apply_rack_connect_cable(rack, zone, from_module, to_module, to_port, amount),
            Action::RackDisconnectCable { rack, zone, cable } => {
                self.apply_rack_disconnect_cable(rack, zone, cable)
            }
            Action::RackPinControl { rack, pin } => self.apply_rack_pin_control(rack, pin),
            Action::RackUnpinControl { rack, index } => self.apply_rack_unpin_control(rack, index),
            Action::RackAddModulator { rack, kind, name } => {
                self.apply_rack_add_modulator(rack, kind, name)
            }
            Action::RackRemoveModulator { rack, modulator } => {
                self.apply_rack_remove_modulator(rack, modulator)
            }
            Action::RackSetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => self.apply_rack_set_modulator_bypass(rack, modulator, bypassed),
            Action::RackSetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => self.apply_rack_set_modulator_trigger_lane(rack, modulator, lane),
            Action::RackAddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => self.apply_rack_add_mod_link(rack, from_mod, target, amount),
            Action::RackRemoveModLink { rack, link } => self.apply_rack_remove_mod_link(rack, link),
            Action::LoadPreset { rack, preset } => self.load_rack_preset(rack, &preset),
            Action::RenameRack { rack, name } => self.apply_rename_rack(rack, name),
            Action::RenameLane { lane, name } => self.apply_rename_lane(lane, name),
            Action::ReorderLane { lane, target_index } => {
                self.apply_reorder_lane(lane, target_index)
            }
            Action::DeleteRack { rack } => self.remove(Removal::Rack(rack)),
            Action::DeleteLane { lane } => self.remove(Removal::Lane(lane)),
            Action::DeletePlacement { placement } => self.delete_placement(placement),
            Action::DeleteSection { section } => self.remove(Removal::Section(section)),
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
            Action::AddEffect { rack, kind } => self.apply_add_effect(rack, kind),
            Action::DeleteEffect { device } => self.remove(Removal::Effect(device)),
            Action::MoveEffect {
                device,
                rack,
                position,
            } => self.apply_move_effect(device, rack, position),
            Action::SetEffectBypass { device, bypassed } => {
                self.apply_set_effect_bypass(device, bypassed)
            }
            Action::RenameEffect { device, name } => self.apply_rename_effect(device, name),
            Action::SetLaneMuted { lane, muted } => self.set_lane_muted(lane, muted),
            Action::SetLaneSolo { lane, solo } => self.set_lane_solo(lane, solo),
            Action::SetRackMuted { rack, muted } => self.set_rack_muted(rack, muted),
            Action::SetRackSolo { rack, solo } => self.set_rack_solo(rack, solo),
            Action::AddLaunchable { lane, entry } => self.add_launchable(lane, entry),
            Action::DropLaunchable { lane, node } => self.drop_launchable(lane, node),
            Action::Launch { lane, entry, at } => self.launch(lane, entry, at),
            Action::Release { lane, at } => self.release_lane(lane, at),
            Action::ReleaseAll { at } => self.release_all(at),
            Action::ToggleLane { lane, at } => self.toggle_lane(lane, at),
            Action::CancelPending { all } => self.cancel_pending(all),
            Action::Advance { steps } => Ok(self.advance(steps)),
            Action::SetTakeArmed { armed } => self.set_take_armed(armed),
            Action::ToggleTakeArmed => self.toggle_take_armed(),
            Action::DiscardTake => self.discard_take_action(),
            Action::SaveTake { to: None } => self.save_take_action(),
            Action::SaveTake { to: Some(to) } => {
                self.save_take_as(to.path().into(), Consent::from_script(&to))
            }
            Action::LoadTake { path } => self.load_or_confirm_take(path),
            Action::KeepOverride { lane } => match lane {
                Some(lane) => self.keep_override(lane),
                None => self.keep_all_overrides(),
            },
            Action::JumpSection { section, at } => self.apply_jump_section(section, at),
            Action::KeepRange { start_bar, end_bar } => self.keep_take_range(start_bar, end_bar),
            Action::Stage => self.start_staging(),
            Action::FinishStaging { choice } => self.finish_staging(choice),
            Action::SetRackOutput { rack, output } => self.apply_set_rack_output(rack, output),
            Action::SetRackSend {
                rack,
                target,
                amount,
            } => self.apply_set_rack_send(rack, target, amount),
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
            } => self.set_score_pin(ScorePin::section(section, address), value, None),
            Action::SetInstanceConductor {
                instance,
                conductor,
            } => self.apply_set_instance_conductor(instance, conductor),
            Action::SetInstanceValue {
                instance,
                address,
                value,
            } => self.set_score_pin(ScorePin::instance(instance, address), value, None),
            Action::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => self.apply_set_section_node_override(section, target, replacement),
            Action::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => self.apply_set_instance_node_override(instance, target, replacement),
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
            Action::ClearMeters { rack } => Ok(self.clear_meters(rack)),
            Action::Play { playing } => self.apply_play(playing),
            Action::Stop => self.apply_stop(),
            Action::PauseAndFade => self.pause_and_fade(),
            Action::AudioPanic => self.apply_audio_panic(),
            Action::RestartAudio => self.apply_restart_audio(),
            Action::RescanAudio => self.apply_rescan_audio(),
            Action::RestartLoop => self.apply_restart_loop(),
            Action::CueSelection { play } => self.cue_selection(play),
            Action::CueSong { step, play } => self.cue_song(step, play),
            Action::SetDeck { visible } => {
                self.set_deck_visible(visible)?;
                Ok(Outcome::default())
            }
            Action::PinDeck { pinned } => {
                self.pin_deck(pinned)?;
                Ok(Outcome::default())
            }
            Action::SetMonitor { visible } => self.set_monitor_visible(visible),
            Action::SetFollow { enabled } => Ok(self.set_follow_enabled(enabled)),
            Action::ToggleFollow => Ok(self.toggle_follow()),
            Action::CueBar { bar } => self.apply_cue_bar(bar),
            Action::Audition { node, length } => self.start_audition(node, length),
            Action::StopAudition => self.stop_audition(),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Save { to } => {
                let (path, then) = (to.path().into(), AfterSave::Stay);
                self.save(Save::Project { path, then }, Consent::from_script(&to))
            }
            Action::Load { path } => self.request_project_action(ProjectRequest::Open(path)),
            Action::ImportExternal { path } => {
                self.request_project_action(ProjectRequest::ImportExternal(path))
            }
            Action::New { title } => self.request_new_project(title),
            Action::Export { to, bars, format } => self.apply_export(&to, bars, format),
            Action::ZoneSelect { rack, zone } => self.apply_zone_select(rack, &zone),
            Action::ZoneStep { rack, delta } => self.apply_zone_step(rack, delta),
            Action::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => self.apply_zone_add(rack, name, midi, sample_path),
            Action::ZoneDuplicate { rack, name } => self.apply_zone_duplicate(rack, name),
            Action::ZoneRemove { rack } => self.apply_zone_remove(rack),
            Action::ZoneSetSample { rack, path } => self.apply_zone_set_sample(rack, path),
            Action::ZoneLoadPreset { rack, preset } => self.apply_zone_load_preset(rack, &preset),
            Action::ZoneRename { rack, name } => self.apply_zone_rename(rack, name),
            Action::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => self.apply_zone_set_range(rack, low_midi, high_midi, root_midi),
            Action::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => self.apply_zone_set_velocity(rack, low_vel, high_vel),
            Action::ZoneSetChoke { rack, choke_group } => {
                self.apply_zone_set_choke(rack, choke_group)
            }
            Action::ZoneImportFolder { rack, folder } => {
                self.apply_zone_import_folder(rack, folder)
            }
            Action::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode,
                loop_start,
                loop_end,
                loop_xfade_ms,
            } => self.apply_set_sampler_region(
                rack,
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
                rack,
                zone,
                module,
                slices,
            } => self.apply_set_sampler_slices(rack, zone, module, slices),
            Action::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => self.apply_slice_to_rack_kit(
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            ),
            Action::WriteSampleRiffMetadata { rack, zone, module } => {
                self.apply_write_sample_riff_metadata(rack, zone, module)
            }
            Action::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => self.apply_process_sample(rack, zone, module, edit),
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
            Action::SetMidiProfile { profile } => self.apply_set_midi_profile(&profile),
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
