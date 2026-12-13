//! Apply typed project and transport requests through their owning operations.
use crate::layout::TileId;
use crate::live_session::{MixFlag, SwitchIntent};
use crate::*;

mod group;
pub(crate) use group::{GroupOperation, SelectionEdit};
pub(crate) mod clipboard;
mod macros;
mod material;
mod menu;
mod mixer;
mod navigation;
pub use mixer::{BypassTarget, MixTarget};
pub(crate) mod playback;
mod rack;
pub(crate) mod recording;
mod sample;
mod session;
mod studio;
pub(crate) mod zones;

use crate::confirmation::{ApprovedReplacement, TakeDisposition};
use crate::live_session::PendingTake;
use crate::perform::TakeDestination;
use cadence_core::rack::ModuleSampleKey;
pub(crate) use material::{push_modulation, TimingChange, TimingField};
pub(crate) use mixer::push_rack_send;
pub(crate) use playback::assets::publication::AssetSave;
pub(crate) use sample::{RegionChange, SliceGesture};

#[cfg(test)]
mod tests;

/// Only a typed host request can supply an explicit take output.
pub(crate) struct ExplicitTake(PathBuf);

impl ExplicitTake {
    pub(crate) fn into_path(self) -> PathBuf {
        self.0
    }
}

/// Project-addressed actions and gestures that need an editor or performance context.
/// A global action names its own subject even when a local lens is focused.
pub(crate) enum Request {
    Action(Action),
    Studio(StudioCommand),
    Radial(crate::radial::RadialCommand),
    Write(document::Write),
    Audition(AuditionRequest),
    Switch(MixTarget, MixFlag, SwitchIntent),
    Bypass(BypassTarget, SwitchIntent),
    ClearLaneSwitches(MixFlag),
    Jam(bool),
    Timing(TimingChange),
    OpenScoreHit {
        lane: Id,
        placement: Id,
        step: u32,
    },
    ExactNote {
        target: editing::NoteTarget,
        field: editing::NoteField,
        native: f32,
    },
    SelectSteps(workspace::MaterialRange),
    SelectScore(workspace::ScoreRange),
    PickMaterial(usize, workspace::MaterialPick),
    Selection(SelectionEdit),
    CopySpan(usize),
    KeepSelectedTake,
    SaveTake(TakeDestination),
    ConfirmTake(ApprovedReplacement<PendingTake>, TakeDisposition),
    SaveAsset(AssetSave),
    LoadMidiProfile(PathBuf),
    Directory(SettingsDirKind, preferences::DirectoryEdit),
    TogglePlay,
    ReviewStage,
    FireFromJam,
    BankSection(usize),
    SongSection(usize),
    CreateInTile {
        name: String,
        body: NodeBody,
        tile: Option<TileId>,
    },
    ForkInTile {
        source: Id,
        tile: TileId,
    },
    SectionLength(Id, u32, bool),
    SectionKey(Id, cadence_core::material::Key, bool),
    SectionMeter(Id, Option<cadence_core::music::TimeSignature>, bool),
    Repatch {
        rack: Id,
        zone: u16,
        cable: u16,
        to_module: u16,
        to_port: InPort,
    },
    SupplyPresets(PresetCatalog),
    InstallPreset(Id, RackPreset),
    ZoneTemplate(Id, zones::AddZoneTemplate),
    ZonePreset(Id, String),
    RenameZone(Id, u16, String),
    MacroPosition(u8, f32, Option<document::CoalesceKey>),
    SampleRegion(ModuleSampleKey, RegionChange, document::CoalesceKey, bool),
    MoveSlice {
        target: ModuleSampleKey,
        index: usize,
        frame: usize,
        gesture: SliceGesture,
    },
}

/// Closed set of inputs accepted by [`App::apply`]. Hosts supply [`Action`].
/// Gestures and prepared edits are constructed inside the session.
pub struct SessionCommand(Request);

impl From<SelectionEdit> for SessionCommand {
    fn from(edit: SelectionEdit) -> Self {
        Self(Request::Selection(edit))
    }
}

impl From<Action> for SessionCommand {
    fn from(action: Action) -> Self {
        Self(Request::Action(action))
    }
}
impl From<Request> for SessionCommand {
    fn from(request: Request) -> Self {
        Self(request)
    }
}
impl From<AuditionRequest> for SessionCommand {
    fn from(request: AuditionRequest) -> Self {
        Self(Request::Audition(request))
    }
}

impl From<TimingChange> for SessionCommand {
    fn from(change: TimingChange) -> Self {
        Self(Request::Timing(change))
    }
}

impl From<StudioCommand> for SessionCommand {
    fn from(command: StudioCommand) -> Self {
        Self(Request::Studio(command))
    }
}

impl From<FileHubTarget> for SessionCommand {
    fn from(target: FileHubTarget) -> Self {
        StudioCommand::FileHub(target).into()
    }
}

impl From<TransportCommand> for SessionCommand {
    fn from(command: TransportCommand) -> Self {
        Self(Request::Studio(StudioCommand::Transport(command)))
    }
}

impl From<document::Write> for SessionCommand {
    fn from(write: document::Write) -> Self {
        Self(Request::Write(write))
    }
}

impl SessionCommand {
    pub fn copy_span(count: usize) -> Self {
        Self(Request::CopySpan(count))
    }

    /// Use an explicit preset library across project changes until the next rescan.
    pub fn supply_presets(presets: PresetCatalog) -> Self {
        Self(Request::SupplyPresets(presets))
    }

    /// Set performance mode explicitly, independent of the current shortcut context.
    pub fn jam(enabled: bool) -> Self {
        Self(Request::Jam(enabled))
    }

    fn execute(self, app: &mut App) -> Result<Outcome> {
        match self.0 {
            Request::Action(action) => action.execute(app),
            Request::Studio(command) => command.execute(app),
            Request::Radial(command) => command.execute(app),
            Request::Audition(request) => request.execute(app),
            Request::Write(write) => write.publish(app),
            Request::Switch(target, flag, intent) => target.change(app, flag, intent),
            Request::Bypass(target, intent) => target.change(app, intent),
            Request::ClearLaneSwitches(flag) => app.clear_every_lane_flag(flag),
            Request::Jam(enabled) => app.set_performance_mode(enabled),
            Request::Timing(change) => change.execute(app),
            Request::SaveTake(target) => app.publish_take(target),
            Request::ConfirmTake(approval, disposition) => {
                app.confirm_take_change(approval, disposition)
            }
            Request::SaveAsset(save) => save.execute(app),
            Request::Directory(kind, edit) => app.edit_config_directory(kind, edit),
            Request::LoadMidiProfile(path) => app.load_midi_profile_from_path(&path),
            Request::OpenScoreHit {
                lane,
                placement,
                step,
            } => app.visit_placement(workspace::PlacementVisit::Hit {
                lane,
                placement,
                step,
            }),
            Request::ExactNote {
                target,
                field,
                native,
            } => app.on_authored_song(|app| target.edit(Dispatch(app), field, native)),
            Request::SelectSteps(range) => {
                app.suspend_follow();
                app.select_material_range(range);
                Ok(Outcome::default())
            }
            Request::SelectScore(range) => {
                app.suspend_follow();
                app.select_score_range(range);
                Ok(Outcome::default())
            }
            Request::PickMaterial(step, pick) => app.pick_material(step, pick),
            Request::Selection(edit) => edit.execute(app),
            Request::CopySpan(count) => app.copy_span(count),
            Request::KeepSelectedTake => app.keep_take_selection(),
            Request::TogglePlay => app.apply_play(!app.live().playing),
            Request::ReviewStage => app.toggle_stage_key(),
            Request::FireFromJam => app.fire_from_jam(),
            Request::BankSection(slot) => app.trigger_bank_section_key(slot),
            Request::SongSection(index) => app.trigger_section_jump(index),
            Request::CreateInTile { name, body, tile } => {
                app.apply_create_node(Some(name), body, tile)
            }
            Request::ForkInTile { source, tile } => app.apply_fork_node(source, None, Some(tile)),
            Request::SectionLength(id, steps, coalesce) => {
                app.apply_resize_section_with_coalesce(id, steps, Some(coalesce))
            }
            Request::SectionKey(id, key, coalesce) => {
                app.apply_set_section_key_with_coalesce(id, Some(key), Some(coalesce))
            }
            Request::SectionMeter(id, meter, coalesce) => {
                app.apply_set_section_time_signature_coalesced(id, meter, coalesce)
            }
            Request::Repatch {
                rack,
                zone,
                cable,
                to_module,
                to_port,
            } => app.apply_rack_repatch_cable(rack, zone, cable, to_module, to_port),
            Request::ZoneTemplate(rack, template) => app.add_rack_zone_template(rack, template),
            Request::ZonePreset(rack, preset) => app.add_rack_zone_from_preset(rack, &preset),
            Request::RenameZone(rack, zone, name) => app.rename_zone(rack, zone, &name),
            Request::MacroPosition(index, value, key) => {
                app.edit_macro(index, value, macros::MacroEdit::ByHand(key))
            }
            Request::SampleRegion(target, change, key, repeat) => {
                app.edit_sample_region(target, change, Some((key, repeat)))
            }
            Request::MoveSlice {
                target,
                index,
                frame,
                gesture,
            } => app.move_slice(target, index, frame, gesture),
            Request::SupplyPresets(presets) => app.supply_presets(presets),
            Request::InstallPreset(rack, preset) => {
                app.on_authored_song(|app| app.apply_loaded_rack_preset(rack, preset))
            }
        }
    }
}

/// Save a portable copy and return the file report to the calling host.
pub struct SaveBundle(pub PathBuf);

/// A command has one result type. Cursor changes are infallible, while
/// musical operations can fail or produce effects for the host.
pub trait Command: sealed::Execute {}
impl<T: sealed::Execute> Command for T {}

mod sealed {
    use super::*;

    pub trait Execute {
        type Output;
        fn run(self, session: Dispatch<'_>) -> Self::Output;
    }

    impl<T: Into<SessionCommand>> Execute for T {
        type Output = Result<Outcome>;
        fn run(self, session: Dispatch<'_>) -> Self::Output {
            self.into().execute(session.0)
        }
    }

    impl Execute for SaveBundle {
        type Output = Result<cadence_core::store::BundleReport>;
        fn run(self, session: Dispatch<'_>) -> Self::Output {
            session.0.save_bundle(&self.0)
        }
    }

    impl Execute for Cursor {
        type Output = ();
        fn run(self, session: Dispatch<'_>) {
            self.place(session)
        }
    }
}

/// Only the dispatcher can grant a command access to the live session.
pub struct Dispatch<'a>(&'a mut App);

impl<'a> Dispatch<'a> {
    pub(super) fn session(self) -> &'a mut App {
        self.0
    }
}

impl App {
    /// Execute one typed command and reconcile the visible workspace on either outcome.
    pub fn apply<C: Command>(&mut self, command: C) -> C::Output {
        let result = command.run(Dispatch(self));
        self.sync_viewports();
        result
    }

    fn commit_edit(&mut self, edit: Edit) -> Result<Outcome> {
        let label = self.describe_edit(&edit);
        self.commit(vec![edit], label)
    }

    fn commit_transaction(&mut self, edits: Vec<Edit>) -> Result<Outcome> {
        self.commit(edits, "Committed musical transaction".into())
    }

    fn set_param(&mut self, address: ParamRef, value: f32) -> Result<Outcome> {
        let label = self.describe_param(address, value);
        self.commit_param(address, value, label, None)
    }

    fn clear_meters(&mut self, rack: Option<RackRef>) -> Outcome {
        self.set_status(match rack {
            Some(r) => format!("Cleared peak/clip hold on {}", self.rack_name(r)),
            None => "Cleared all peak/clip holds".into(),
        });
        Outcome {
            clear_mixer_meters: Some(rack),
            ..Outcome::default()
        }
    }

    fn set_monitor_visible(&mut self, visible: bool) -> Result<Outcome> {
        self.set_output_visible(visible)?;
        self.set_status(format!(
            "Output monitor {}",
            if visible { "shown" } else { "hidden" }
        ));
        Ok(Outcome::default())
    }

    fn toggle_take_armed(&mut self) -> Result<Outcome> {
        self.set_take_armed(!self.takes().armed)
    }

    fn cue_selection(&mut self, play: bool) -> Result<Outcome> {
        self.cue_song(self.arrange_ui().step as usize, play)
    }
}

impl Action {
    fn execute(self, app: &mut App) -> Result<Outcome> {
        match self {
            // Transport, live mix and inspection can follow a trial. File
            // operations decide when to adopt a successfully prepared result.
            Action::GetState => Ok(Outcome::default()),
            // History suspends a browser trial only when stepping the document.
            Action::Undo => app.step_history(HistoryStep::Undo),
            Action::Redo => app.step_history(HistoryStep::Redo),
            Action::InspectArrangementEvent { event } => app.apply_inspect_arrangement_event(event),
            Action::InspectAssets => Ok(app.apply_inspect_assets()),
            Action::LoadGrooveBank { path } => app.load_filter_groove_bank_from_path(&path),
            Action::ReloadPresets => app.apply_reload_presets(),
            Action::ReloadGrooveBank => app.reload_filter_groove_bank(),
            Action::SaveBundle { dir } => app.save_bundle(&dir).map(|_| Outcome::default()),
            Action::Inspect { node } => Ok(Outcome {
                inspection: Some(InspectionReport::Node(Box::new(app.inspect(node)))),
                ..Outcome::default()
            }),
            Action::SetLaneMuted { lane, muted } => {
                MixTarget::Lane(lane).change(app, MixFlag::Mute, SwitchIntent::Set(muted))
            }
            Action::SetLaneSolo { lane, solo } => {
                MixTarget::Lane(lane).change(app, MixFlag::Solo, SwitchIntent::Set(solo))
            }
            Action::SetRackMuted { rack, muted } => {
                MixTarget::Rack(rack).change(app, MixFlag::Mute, SwitchIntent::Set(muted))
            }
            Action::SetRackSolo { rack, solo } => {
                MixTarget::Rack(rack).change(app, MixFlag::Solo, SwitchIntent::Set(solo))
            }
            Action::ClearMeters { rack } => Ok(app.clear_meters(rack)),
            Action::Play { playing } => app.apply_play(playing),
            Action::Stop => app.apply_stop(),
            Action::StopAudition => app.stop_audition(),
            Action::AudioPanic => app.apply_audio_panic(),
            Action::Advance { steps } => Ok(app.advance(steps)),
            Action::CueSelection { play } => app.cue_selection(play),
            Action::CueSong { step, play } => app.cue_song(step, play),
            Action::CueBar { bar } => app.apply_cue_bar(bar),
            Action::SetFollow { enabled } => Ok(app.set_follow_enabled(enabled)),
            Action::ToggleFollow => Ok(app.toggle_follow()),
            Action::Save { path } => app.apply_save(path),
            Action::SaveTake { path: None } => app.quick_save_take(),
            Action::SaveTake { path: Some(path) } => {
                app.publish_take(TakeDestination::Explicit(ExplicitTake(path)))
            }
            Action::DiscardTake => app.request_discard_take(),
            Action::Load { path } => app.apply_load(path),
            Action::ImportExternal { path } => app.apply_import_external(path),
            Action::New { title } => app.apply_new(title),
            Action::Export { path, bars } => app.apply_export(path, bars),

            // Resolve targets and build edits only after suspending the trial.
            // The guard keeps the match exhaustive for every action below.
            _ if app.has_preview_browser() => app.on_authored_song(|app| self.execute(app)),
            Action::SetArrangeView { view } => app.set_arrange_view(view),
            Action::SelectArrangementEvent { event } => app.select_arrangement_event(event),
            Action::ReloadSamples => Ok(app.apply_reload_samples()),
            Action::SavePreset { rack, path } => app.apply_save_preset(rack, path),
            Action::SelectNode { node } => navigation::select_node(app, node),
            Action::SelectLane { lane } => navigation::open_lane(app, lane),
            Action::SelectPlacement { placement } => {
                app.visit_placement(workspace::PlacementVisit::Named(placement))
            }
            Action::SelectRack { rack } => navigation::open_rack(app, rack),
            Action::SelectEffect { device } => navigation::open_effect(app, device),
            Action::Edit { edit } => app.commit_edit(edit),
            Action::Transaction { edits } => app.commit_transaction(edits),
            Action::CreateNode { name, body } => app.apply_create_node(name, body, None),
            Action::RenameNode { node, name } => app.apply_rename_node(node, name),
            Action::DeleteNode { node } => app.delete_node_safe(node),
            Action::ResizeNode { node, length } => app.apply_resize_node(node, length),
            Action::SetNodeBypass { node, bypassed } => {
                app.commit_edit(Edit::SetNodeBypass { node, bypassed })
            }
            Action::SetParam {
                address: address @ ParamRef::Node { .. },
                value,
            } => app.commit_edit(Edit::SetParam { address, value }),
            Action::SetNote { node, step, events } => app.apply_set_note(node, step, events),
            Action::SetRhythm { node, step, active } => app.apply_set_rhythm(node, step, active),
            Action::SetValue { node, step, value } => app.apply_set_value(node, step, value),
            Action::SetValueMode { node, mode } => {
                let (edit, label) = value_editor::plan_value_mode(app.project(), node, Some(mode))?;
                app.commit(vec![edit], label)
            }
            Action::VaryNode { base, name } => app.apply_vary_node(base, name),
            Action::DetachNode { node, name } => app.apply_detach_node(node, name),
            Action::SetVariationStep { node, step, events } => {
                app.apply_set_variation_step(node, step, events)
            }
            Action::ForkNode { source, name } => app.apply_fork_node(source, name, None),
            Action::FreezeNode {
                source,
                name,
                start,
                length,
            } => app.apply_freeze_node(source, name, start, length),
            Action::ExtractRhythm { source, name } => app.apply_extract_rhythm(source, name),
            Action::ExtractContour { source, name } => app.apply_extract_contour(source, name),
            Action::Wrap {
                site,
                transform,
                side,
                name,
            } => app.apply_wrap(site, transform, side, name),
            Action::Unwrap { site, stage } => app.apply_unwrap(site, stage),
            Action::ReorderChain {
                site,
                stage,
                direction,
            } => app.apply_reorder_chain(site, stage, direction),
            Action::CreateRack { name, role, sound } => app.apply_create_rack(name, role, sound),
            Action::CreateLane { name, rack } => app.apply_create_lane(name, rack),
            Action::UpdateLane { lane, rack, voice } => app.apply_update_lane(lane, rack, voice),
            Action::PlacedLane {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => app.apply_placed_lane(material::PlacedLaneSpec {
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
            } => app.apply_place_node(material::PlaceNodeSpec {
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
            } => app.apply_set_exception(placement, step, events),
            Action::SetParam { address, value } => app.set_param(address, value),
            Action::SetRackPatch { rack, patch } => app.commit(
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
            } => app.apply_rack_add_module(rack, zone, kind, name),
            Action::RackRemoveModule { rack, zone, module } => {
                app.apply_rack_remove_module(rack, zone, module)
            }
            Action::RackRenameModule {
                rack,
                zone,
                module,
                name,
            } => app.apply_rack_rename_module(rack, zone, module, name),
            Action::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => {
                BypassTarget::Module { rack, zone, module }.change(app, SwitchIntent::Set(bypassed))
            }
            Action::RackSetZoneMuted { rack, zone, muted } => {
                MixTarget::Zone { rack, zone }.change(app, MixFlag::Mute, SwitchIntent::Set(muted))
            }
            Action::RackSetZoneSolo { rack, zone, solo } => {
                MixTarget::Zone { rack, zone }.change(app, MixFlag::Solo, SwitchIntent::Set(solo))
            }
            Action::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => app.apply_rack_connect_cable(rack, zone, from_module, to_module, to_port, amount),
            Action::RackDisconnectCable { rack, zone, cable } => {
                app.apply_rack_disconnect_cable(rack, zone, cable)
            }
            Action::RackPinControl { rack, pin } => app.apply_rack_pin_control(rack, pin),
            Action::RackUnpinControl { rack, index } => app.apply_rack_unpin_control(rack, index),
            Action::RackAddModulator { rack, kind, name } => {
                app.apply_rack_add_modulator(rack, kind, name)
            }
            Action::RackRemoveModulator { rack, modulator } => {
                app.apply_rack_remove_modulator(rack, modulator)
            }
            Action::RackSetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => BypassTarget::RackMod { rack, modulator }.change(app, SwitchIntent::Set(bypassed)),
            Action::RackSetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => app.apply_rack_set_modulator_trigger_lane(rack, modulator, lane),
            Action::RackAddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => app.apply_rack_add_mod_link(rack, from_mod, target, amount),
            Action::RackRemoveModLink { rack, link } => app.apply_rack_remove_mod_link(rack, link),
            Action::LoadPreset { rack, preset } => app.load_rack_preset(rack, &preset),
            Action::RenameRack { rack, name } => app.apply_rename_rack(rack, name),
            Action::RenameLane { lane, name } => app.apply_rename_lane(lane, name),
            Action::ReorderLane { lane, target_index } => {
                app.apply_reorder_lane(lane, target_index)
            }
            Action::DeleteRack { rack } => app.delete_rack_safe(rack),
            Action::DeleteLane { lane } => app.delete_lane_safe(lane),
            Action::DeletePlacement { placement } => app.apply_delete_placement(placement),
            Action::DeleteSection { section } => app.delete_section_confirmed(section),
            Action::DeleteModulation { modulation } => app.apply_delete_modulation(modulation),
            Action::DeleteDuck { duck } => app.apply_delete_duck(duck),
            Action::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => app.apply_update_duck(duck, name, source_lane, target, depth, recovery_ms),
            Action::AddEffect { rack, kind } => app.apply_add_effect(rack, kind),
            Action::DeleteEffect { device } => app.apply_delete_effect(device),
            Action::MoveEffect {
                device,
                rack,
                position,
            } => app.apply_move_effect(device, rack, position),
            Action::SetEffectBypass { device, bypassed } => {
                BypassTarget::Effect(device).change(app, SwitchIntent::Set(bypassed))
            }
            Action::RenameEffect { device, name } => app.apply_rename_effect(device, name),
            Action::AddLaunchable { lane, entry } => app.add_launchable(lane, entry),
            Action::DropLaunchable { lane, node } => app.drop_launchable(lane, node),
            Action::Launch { lane, entry, at } => app.launch(lane, entry, at),
            Action::Release { lane, at } => app.release_lane(lane, at),
            Action::ReleaseAll { at } => app.release_all(at),
            Action::ToggleLane { lane, at } => app.toggle_lane(lane, at),
            Action::CancelPending { all } => app.cancel_pending(all),
            Action::SetTakeArmed { armed } => app.set_take_armed(armed),
            Action::ToggleTakeArmed => app.toggle_take_armed(),
            Action::LoadTake { path } => app.load_or_confirm_take(path),
            Action::KeepOverride { lane } => match lane {
                Some(lane) => app.keep_override(lane),
                None => app.keep_all_overrides(),
            },
            Action::JumpSection { section, at } => {
                app.jump_to_section_id(section, app.section_key_char(section), at)
            }
            Action::KeepRange { start_bar, end_bar } => app.keep_take_range(start_bar, end_bar),
            Action::Stage => app.start_staging(),
            Action::FinishStaging { choice } => app.finish_staging(choice),
            Action::SetRackOutput { rack, output } => app.apply_set_rack_output(rack, output),
            Action::SetRackSend {
                rack,
                target,
                amount,
            } => app.apply_set_rack_send(rack, target, amount),
            Action::CreateSection {
                name,
                start_step,
                length_steps,
            } => app.apply_create_section(name, start_step, length_steps),
            Action::PlaceSection {
                section,
                start_step,
            } => app.apply_place_section(section, start_step),
            Action::UnplaceSection { instance } => app.apply_unplace_section(instance),
            Action::MoveSectionInstance {
                instance,
                start_step,
            } => app.apply_move_section_instance(instance, start_step),
            Action::RenameSection { section, name } => app.apply_rename_section(section, name),
            Action::ResizeSection {
                section,
                length_steps,
            } => app.apply_resize_section(section, length_steps),
            Action::SetSectionKey { section, key } => app.apply_set_section_key(section, key),
            Action::SetSectionHarmony { section, harmony } => {
                app.apply_set_section_harmony(section, harmony)
            }
            Action::SetSectionTempo { section, bpm } => app.apply_set_section_tempo(section, bpm),
            Action::SetSectionTimeSignature {
                section,
                time_signature,
            } => app.apply_set_section_time_signature(section, time_signature),
            Action::SetSectionFeel { section, amount } => {
                app.apply_set_section_feel(section, amount)
            }
            Action::SetSectionValue {
                section,
                address,
                value,
            } => app.set_score_pin(ScorePin::section(section, address), value, None),
            Action::SetInstanceConductor {
                instance,
                conductor,
            } => app.apply_set_instance_conductor(instance, conductor),
            Action::SetInstanceValue {
                instance,
                address,
                value,
            } => app.set_score_pin(ScorePin::instance(instance, address), value, None),
            Action::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => app.apply_set_section_node_override(section, target, replacement),
            Action::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => app.apply_set_instance_node_override(instance, target, replacement),
            Action::CaptureSection { section, at_step } => app.capture_section(section, at_step),
            Action::DetachSection { section, at_step } => app.detach_section(section, at_step),
            Action::OwnSectionBlock { placement } => app.own_section_block(placement),
            Action::RevertSectionBlock { placement } => app.revert_section_block(placement),
            Action::OpenLocalScope { placement } => app.inspect_local_placement(placement),
            Action::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => app.apply_silence_lane(lane, start_step, length_steps, section, instance),
            Action::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => app.apply_update_placement(material::UpdatePlacementSpec {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            }),
            Action::SetTempo { bpm } => app.apply_set_tempo(bpm),
            Action::SetTimeSignature { time_signature } => {
                app.apply_set_time_signature(time_signature)
            }
            Action::SetBars { bars } => app.apply_set_bars(bars),
            Action::SetKey { root_midi, scale } => app.apply_set_key(root_midi, scale),
            Action::SetTitle { title } => app.apply_set_title(title),
            Action::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => TimingChange::Set {
                launch,
                edits,
                late_tolerance_steps,
            }
            .execute(app),
            Action::SetFilterEnvSource { device, node } => {
                app.apply_set_filter_env_source(device, node)
            }
            Action::SetSongHarmony { node } => app.set_song_harmony(node),
            Action::SetSongFeel { amount } => app.set_song_feel(amount, false),
            Action::SetEndRule { rule } => app.set_end_rule(rule),
            Action::ToggleLoop => app.toggle_song_loop(),
            Action::DisableLoop => app.disable_loop(),
            Action::ClearLoop => app.clear_loop_region(),
            Action::SetLoopRegion {
                start_step,
                length_steps,
            } => {
                ensure!(length_steps > 0, "A loop is at least 1 bar long");
                app.activate_loop((start_step, start_step.saturating_add(length_steps)))
            }
            Action::LoopSection { section } => app.apply_loop_section(section),
            Action::AddModulation { name, target, node } => {
                app.apply_add_modulation(name, target, node)
            }
            Action::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => app.apply_add_duck(name, source_lane, target, depth, recovery_ms),
            Action::RestartAudio => app.apply_restart_audio(),
            Action::RescanAudio => app.apply_rescan_audio(),
            Action::RestartLoop => app.apply_restart_loop(),
            Action::SetDeck { visible } => {
                app.set_deck_visible(visible)?;
                Ok(Outcome::default())
            }
            Action::PinDeck { pinned } => {
                app.pin_deck(pinned)?;
                Ok(Outcome::default())
            }
            Action::SetMonitor { visible } => app.set_monitor_visible(visible),
            Action::Audition { node, length } => app.start_audition(node, length),
            Action::ZoneSelect { rack, zone } => app.apply_zone_select(rack, &zone),
            Action::ZoneStep { rack, delta } => app.apply_zone_step(rack, delta),
            Action::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => app.apply_zone_add(rack, name, midi, sample_path),
            Action::ZoneDuplicate { rack, name } => app.apply_zone_duplicate(rack, name),
            Action::ZoneRemove { rack } => app.apply_zone_remove(rack),
            Action::ZoneSetSample { rack, path } => app.apply_zone_set_sample(rack, path),
            Action::ZoneLoadPreset { rack, preset } => app.apply_zone_load_preset(rack, &preset),
            Action::ZoneRename { rack, name } => app.apply_zone_rename(rack, name),
            Action::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => app.apply_zone_set_range(rack, low_midi, high_midi, root_midi),
            Action::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => app.apply_zone_set_velocity(rack, low_vel, high_vel),
            Action::ZoneSetChoke { rack, choke_group } => {
                app.apply_zone_set_choke(rack, choke_group)
            }
            Action::ZoneImportFolder { rack, folder } => app.apply_zone_import_folder(rack, folder),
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
            } => app.edit_sample_region(
                module_sample_key(rack, zone, module),
                RegionChange {
                    sample_start,
                    sample_end,
                    loop_mode,
                    loop_start,
                    loop_end,
                    loop_xfade_ms,
                },
                None,
            ),
            Action::SetSamplerSlices {
                rack,
                zone,
                module,
                slices,
            } => app.apply_set_sampler_slices(rack, zone, module, slices),
            Action::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => app.apply_slice_to_rack_kit(
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            ),
            Action::WriteSampleRiffMetadata { rack, zone, module } => {
                app.apply_write_sample_riff_metadata(rack, zone, module)
            }
            Action::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => app.apply_process_sample(rack, zone, module, edit),
            Action::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => app.prepare_bounce(scope, name, create_lane, target),
            Action::ToggleAudioRecord => app.toggle_audio_recording(),
            Action::StartAudioRecord {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            } => app.start_audio_recording(StartRecordingOpts {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            }),
            Action::StopAudioRecord => app.stop_audio_recording(),
            Action::CancelAudioRecord => app.cancel_audio_recording(),
            Action::CycleInputMonitor => app.cycle_input_monitor(),
            Action::SetMidiProfile { profile } => app.apply_set_midi_profile(profile),
            Action::SetMidiPadMode { mode } => Ok(app.set_midi_pad_mode_choice(mode)),
            Action::SetMidiPickup { enabled } => Ok(app.set_midi_pickup_choice(enabled)),
            Action::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => app.apply_configure_audio_input(device, mode, latency_ms, monitor),
            Action::SetMacro { index, value } => {
                app.edit_macro(index, value, macros::MacroEdit::Written)
            }
            Action::LiveValue { target, value } => app.apply_live_value(target, value),
            Action::ReleaseLiveValues => app.release_live_values(),
            Action::KeepLiveValue { target, flatten } => app.keep_live_value(target, flatten),
            Action::KeepAllLiveValues { flatten } => app.keep_all_live_values(flatten),
            Action::RenameMacro { index, name } => app.apply_rename_macro(index, name),
            Action::BindMacro {
                index,
                target,
                min,
                max,
            } => app.apply_bind_macro(index, target, min, max),
            Action::UnbindMacro { index, binding } => app.apply_unbind_macro(index, binding),
            Action::ClearMacro { index } => app.apply_clear_macro(index),
        }
    }
}
