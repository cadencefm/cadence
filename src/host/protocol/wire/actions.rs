//! Declarative wire JSON action schema (`ActionDto`) and exhaustive bidirectional codecs.
//!
//! Every wire action is declared once in [`wire_actions!`], generating [`ActionDto`],
//! `TryFrom<ActionDto> for HostOp`, and an exhaustive `TryFrom<&HostOp> for ActionDto`
//! with zero wildcard fallbacks on any `cadence-app` operation enum.
use super::primitives::*;
use super::HostOp;
use anyhow::{anyhow, Result};
use cadence_app::{
    HardwareOp, HistoryStep, LiveMixTarget, LiveOp, LoopChange, MaterialEdit, MixFlag, ParamOp,
    RackOp, RecordingMode, SampleSongOp, ScoreEdit, SessionOp, SongOp, StartRecordingOpts,
    SwitchIntent, ViewOp, WorkspaceOp,
};
use cadence_core::material::{Id, PhaseMode};
use cadence_core::midi_map::MidiPadMode;
use cadence_core::mixer::{RackModKindTag, RackRole};
use cadence_core::music::EndRule;
use cadence_core::params::ValueMode;
use cadence_core::rack::{InPort, ModuleKindTag, SampleLoopMode};
use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
use cadence_formats::dto::deserialize_double_option;
use cadence_formats::dto::inspect::EventKeyDto;
use cadence_formats::dto::project::{
    ConductorSlotsDto, ContextModeDto, EditDto, KeyDto, LaunchableDto, NodeBodyDto, TransformOpDto,
    VoiceSlotsDto,
};
use cadence_formats::dto::rack::{PanelPinDto, RackModTargetDto, RackPatchDto, SampleSliceDto};
use cadence_formats::dto::{
    BoundaryDto, ChoiceDto, EditTimingDto, NoteEventDto, ParamRefDto, RackRefDto, TimeSignatureDto,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

macro_rules! wire_actions {
    (
        host_units [ $( $h_unit:ident ),* $(,)? ]
        host_structs [
            $( $h_struct:ident { $( $(#[$h_attr:meta])* $h_field:ident : $h_ty:ty ),* $(,)? } ),* $(,)?
        ]
        groups [
            $(
                $group_name:ident : $inner_ty:ident => |$wrap_var:ident| $wrap_expr:expr ; {
                    units [ $( $u_dto:ident => $u_op:ident ),* $(,)? ]
                    structs [
                        $( $s_dto:ident => $s_op:ident { $( $(#[$s_attr:meta])* $s_field:ident : $s_ty:ty ),* $(,)? } ),* $(,)?
                    ]
                    custom_units [
                        $( $cu_dto:ident { decode => $cu_dec:expr, encode: $cu_pat:pat => $cu_enc:expr $(,)? } ),* $(,)?
                    ]
                    custom_structs [
                        $( $cs_dto:ident { $( $(#[$cs_attr:meta])* $cs_field:ident : $cs_ty:ty ),* $(,)? } { decode => $cs_dec:expr, encode: $cs_pat:pat => $cs_enc:expr $(,)? } ),* $(,)?
                    ]
                    non_wire [
                        $( $nw_pat:pat => $nw_msg:literal ),* $(,)?
                    ]
                }
            ),* $(,)?
        ]
    ) => {
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
        pub enum ActionDto {
            $( $h_unit, )*
            $( $h_struct { $( $(#[$h_attr])* $h_field : $h_ty, )* }, )*
            $(
                $( $u_dto, )*
                $( $s_dto { $( $(#[$s_attr])* $s_field : $s_ty, )* }, )*
                $( $cu_dto, )*
                $( $cs_dto { $( $(#[$cs_attr])* $cs_field : $cs_ty, )* }, )*
            )*
        }

        impl TryFrom<ActionDto> for HostOp {
            type Error = anyhow::Error;

            fn try_from(dto: ActionDto) -> Result<Self> {
                Ok(match dto {
                    $( ActionDto::$h_unit => HostOp::$h_unit, )*
                    $(
                        ActionDto::$h_struct { $( $h_field, )* } => HostOp::$h_struct {
                            $( $h_field: ActionField::decode($h_field)?, )*
                        },
                    )*
                    $(
                        $(
                            ActionDto::$u_dto => {
                                let $wrap_var = $inner_ty::$u_op;
                                $wrap_expr
                            }
                        )*
                        $(
                            ActionDto::$s_dto { $( $s_field, )* } => {
                                let $wrap_var = $inner_ty::$s_op {
                                    $( $s_field: ActionField::decode($s_field)?, )*
                                };
                                $wrap_expr
                            }
                        )*
                        $( ActionDto::$cu_dto => $cu_dec, )*
                        $( ActionDto::$cs_dto { $( $cs_field, )* } => $cs_dec, )*
                    )*
                })
            }
        }

        $(
            #[allow(non_snake_case)]
            fn $group_name(op: &$inner_ty) -> Result<ActionDto> {
                Ok(match op {
                    $( $inner_ty::$u_op => ActionDto::$u_dto, )*
                    $(
                        $inner_ty::$s_op { $( $s_field, )* } => ActionDto::$s_dto {
                            $( $s_field: ActionField::encode($s_field), )*
                        },
                    )*
                    $( $cu_pat => $cu_enc, )*
                    $( $cs_pat => $cs_enc, )*
                    $( $nw_pat => return Err(anyhow!(concat!($nw_msg, ": {:?}"), op)), )*
                })
            }
        )*

        impl TryFrom<&HostOp> for ActionDto {
            type Error = anyhow::Error;

            fn try_from(action: &HostOp) -> Result<Self> {
                match action {
                    $( HostOp::$h_unit => Ok(Self::$h_unit), )*
                    $(
                        HostOp::$h_struct { $( $h_field, )* } => Ok(Self::$h_struct {
                            $( $h_field: ActionField::encode($h_field), )*
                        }),
                    )*
                    HostOp::View(op) => encode_view(op),
                    HostOp::Live(op) => encode_live(op),
                    HostOp::Song(SongOp::Material(op)) => encode_material(op),
                    HostOp::Song(SongOp::Score(op)) => encode_score(op),
                    HostOp::Song(SongOp::Rack(op)) => encode_rack(op),
                    HostOp::Song(SongOp::Sample(op)) => encode_sample(op),
                    HostOp::Song(SongOp::Param(op)) => encode_param(op),
                    HostOp::Song(SongOp::History(op)) => encode_history(op),
                    HostOp::Hardware(op) => encode_hardware(op),
                    HostOp::Session(op) => encode_session(op),
                }
            }
        }
    };
}

wire_actions! {
    host_units [
        GetState,
        InspectAssets,
    ]
    host_structs [
        Inspect {
            #[serde(default)]
            node: Option<Id>,
        },
    ]
    groups [
        encode_view : ViewOp => |op| HostOp::View(op); {
            units [

            ]
            structs [
            SetArrangeView => SetArrangeView {
        view: ArrangeViewDto,
            },
            SelectArrangementEvent => SelectArrangementEvent {
        event: EventKeyDto,
            },
            InspectArrangementEvent => InspectArrangementEvent {
        #[serde(default)]
        event: Option<EventKeyDto>,
            },
            SelectNode => SelectNode {
        node: Id,
            },
            SelectLane => SelectLane {
        lane: Id,
            },
            SelectPlacement => SelectPlacement {
        placement: Id,
            },
            SelectRack => SelectRack {
        rack: RackRefDto,
            },
            SelectEffect => SelectEffect {
        device: Id,
            },
            OpenLocalScope => OpenLocalScope {
        #[serde(default)]
        placement: Option<Id>,
            },
            ZoneSelect => ZoneSelect {
        #[serde(default)]
        rack: Option<Id>,
        zone: String,
            },
            ZoneStep => ZoneStep {
        #[serde(default)]
        rack: Option<Id>,
        delta: isize,
            },
            ]
            custom_units []
            custom_structs [
                SetMonitor { visible: bool } {
                    decode => HostOp::View(ViewOp::set_monitor(visible)),
                    encode: ViewOp::Workspace(WorkspaceOp::SetMonitor(visible)) => ActionDto::SetMonitor { visible: *visible },
                },
                SetDeck { visible: bool } {
                    decode => HostOp::View(ViewOp::set_deck(visible)),
                    encode: ViewOp::Workspace(WorkspaceOp::SetDeckVisible(visible)) => ActionDto::SetDeck { visible: *visible },
                },
                PinDeck { pinned: bool } {
                    decode => HostOp::View(ViewOp::pin_deck(pinned)),
                    encode: ViewOp::Workspace(WorkspaceOp::SetPinned(pinned)) => ActionDto::PinDeck { pinned: *pinned },
                },
            ]
            non_wire [
                ViewOp::Viewport(_)
                | ViewOp::Cursor(_)
                | ViewOp::Workspace(
                    WorkspaceOp::NextTile(_)
                    | WorkspaceOp::MoveFocus(_)
                    | WorkspaceOp::OnlyFocused
                    | WorkspaceOp::Back
                    | WorkspaceOp::FocusTile(_)
                    | WorkspaceOp::OpenDeck(_)
                    | WorkspaceOp::OpenSoundRack { .. }
                    | WorkspaceOp::ApplyWorkspacePreset(_)
                    | WorkspaceOp::ResizeSplit { .. }
                    | WorkspaceOp::DockTile { .. }
                    | WorkspaceOp::SplitTile { .. }
                    | WorkspaceOp::CloseTile(_)
                    | WorkspaceOp::ToggleTilePin(_)
                    | WorkspaceOp::SetTileKind { .. }
                    | WorkspaceOp::CycleTileKind(_)
                    | WorkspaceOp::ToggleForm
                    | WorkspaceOp::ToggleTileForm(_)
                    | WorkspaceOp::ToggleTileZoom(_)
                    | WorkspaceOp::ActivateTrailCrumb(_)
                ) => "View operation is not representable on wire JSON",
            ]
        },
        encode_live : LiveOp => |op| HostOp::Live(op); {
            units [
            StopAudition => StopAudition,
            Stop => Stop,
            AudioPanic => AudioPanic,
            RestartLoop => RestartLoop,
            Stage => Stage,
            ReleaseLiveValues => ReleaseLiveValues,
            ]
            structs [
            ClearMeters => ClearMeters {
        #[serde(default)]
        rack: Option<RackRefDto>,
            },
            Audition => Audition {
        node: Id,
        #[serde(default)]
        length: Option<usize>,
            },
            Play => Play {
        playing: bool,
            },
            CueSelection => CueSelection {
        #[serde(default)]
        play: bool,
            },
            CueSong => CueSong {
        step: usize,
        #[serde(default)]
        play: bool,
            },
            CueBar => CueBar {
        bar: usize,
            },
            Launch => Launch {
        lane: Id,
        entry: LaunchableDto,
        #[serde(default)]
        at: Option<BoundaryDto>,
            },
            Release => Release {
        lane: Id,
        #[serde(default)]
        at: Option<BoundaryDto>,
            },
            ReleaseAll => ReleaseAll {
        #[serde(default)]
        at: Option<BoundaryDto>,
            },
            ToggleLane => ToggleLane {
        lane: Id,
        #[serde(default)]
        at: Option<BoundaryDto>,
            },
            CancelPending => CancelPending {
        #[serde(default)]
        all: bool,
            },
            Advance => Advance {
        steps: u64,
            },
            JumpSection => JumpSection {
        section: Id,
        #[serde(default)]
        at: Option<BoundaryDto>,
            },
            FinishStaging => FinishStaging {
        choice: StageChoiceDto,
            },
            LiveValue => LiveValue {
        target: ParamRefDto,
        #[serde(default)]
        value: Option<f32>,
            },
            ]
            custom_units [
                ToggleLoop {
                    decode => HostOp::Live(LiveOp::Loop(LoopChange::Toggle)),
                    encode: LiveOp::Loop(LoopChange::Toggle) => ActionDto::ToggleLoop,
                },
                DisableLoop {
                    decode => HostOp::Live(LiveOp::Loop(LoopChange::Disable)),
                    encode: LiveOp::Loop(LoopChange::Disable) => ActionDto::DisableLoop,
                },
                ClearLoop {
                    decode => HostOp::Live(LiveOp::Loop(LoopChange::Clear)),
                    encode: LiveOp::Loop(LoopChange::Clear) => ActionDto::ClearLoop,
                },
                ToggleFollow {
                    decode => HostOp::Live(LiveOp::toggle_follow()),
                    encode: LiveOp::Follow(SwitchIntent::Toggle) => ActionDto::ToggleFollow,
                },
                ToggleTakeArmed {
                    decode => HostOp::Live(LiveOp::toggle_take_armed()),
                    encode: LiveOp::TakeArmed(SwitchIntent::Toggle) => ActionDto::ToggleTakeArmed,
                },
            ]
            custom_structs [
                SetLaneMuted { lane: Id, muted: bool } {
                    decode => HostOp::Live(LiveOp::set_lane_muted(lane, muted)),
                    encode: LiveOp::Mix { target: LiveMixTarget::Lane(lane), flag: MixFlag::Mute, intent: SwitchIntent::Set(muted) }
                        => ActionDto::SetLaneMuted { lane: *lane, muted: *muted },
                },
                SetLaneSolo { lane: Id, solo: bool } {
                    decode => HostOp::Live(LiveOp::set_lane_solo(lane, solo)),
                    encode: LiveOp::Mix { target: LiveMixTarget::Lane(lane), flag: MixFlag::Solo, intent: SwitchIntent::Set(solo) }
                        => ActionDto::SetLaneSolo { lane: *lane, solo: *solo },
                },
                SetRackMuted { rack: RackRefDto, muted: bool } {
                    decode => HostOp::Live(LiveOp::set_rack_muted(ActionField::decode(rack)?, muted)),
                    encode: LiveOp::Mix { target: LiveMixTarget::Rack(rack), flag: MixFlag::Mute, intent: SwitchIntent::Set(muted) }
                        => ActionDto::SetRackMuted { rack: ActionField::encode(rack), muted: *muted },
                },
                SetRackSolo { rack: RackRefDto, solo: bool } {
                    decode => HostOp::Live(LiveOp::set_rack_solo(ActionField::decode(rack)?, solo)),
                    encode: LiveOp::Mix { target: LiveMixTarget::Rack(rack), flag: MixFlag::Solo, intent: SwitchIntent::Set(solo) }
                        => ActionDto::SetRackSolo { rack: ActionField::encode(rack), solo: *solo },
                },
                SetLoopRegion { start_step: u32, length_steps: u32 } {
                    decode => HostOp::Live(LiveOp::Loop(LoopChange::Span { start: start_step, length: length_steps })),
                    encode: LiveOp::Loop(LoopChange::Span { start, length })
                        => ActionDto::SetLoopRegion { start_step: *start, length_steps: *length },
                },
                LoopSection { section: Id } {
                    decode => HostOp::Live(LiveOp::Loop(LoopChange::Section(section))),
                    encode: LiveOp::Loop(LoopChange::Section(section)) => ActionDto::LoopSection { section: *section },
                },
                SetFollow { enabled: bool } {
                    decode => HostOp::Live(LiveOp::set_follow(enabled)),
                    encode: LiveOp::Follow(SwitchIntent::Set(enabled)) => ActionDto::SetFollow { enabled: *enabled },
                },
                SetTakeArmed { armed: bool } {
                    decode => HostOp::Live(LiveOp::set_take_armed(armed)),
                    encode: LiveOp::TakeArmed(SwitchIntent::Set(armed)) => ActionDto::SetTakeArmed { armed: *armed },
                },
            ]
            non_wire [
                LiveOp::Mix {
                    target: LiveMixTarget::Lane(_) | LiveMixTarget::Rack(_),
                    flag: MixFlag::Mute | MixFlag::Solo,
                    intent: SwitchIntent::Toggle,
                }
                | LiveOp::ArmFromHere
                | LiveOp::Take(_) => "Live operation is not representable on wire JSON",
            ]
        },
        encode_material : MaterialEdit => |op| HostOp::Song(SongOp::Material(op)); {
            units [

            ]
            structs [
            Edit => Edit {
        edit: EditDto,
            },
            Transaction => Transaction {
        edits: Vec<EditDto>,
            },
            CreateNode => CreateNode {
        #[serde(default)]
        name: Option<String>,
        body: NodeBodyDto,
            },
            RenameNode => RenameNode {
        node: Id,
        #[serde(default)]
        name: Option<String>,
            },
            DeleteNode => DeleteNode {
        node: Id,
            },
            ResizeNode => ResizeNode {
        node: Id,
        length: usize,
            },
            SetNodeBypass => SetNodeBypass {
        node: Id,
        bypassed: bool,
            },
            SetNote => SetNote {
        node: Id,
        step: u32,
        #[serde(default)]
        events: Vec<NoteEventDto>,
            },
            SetRhythm => SetRhythm {
        node: Id,
        step: usize,
        active: bool,
            },
            SetValue => SetValue {
        node: Id,
        step: u32,
        #[serde(default)]
        value: Option<f32>,
            },
            SetValueMode => SetValueMode {
        node: Id,
        mode: ChoiceDto<ValueMode>,
            },
            VaryNode => VaryNode {
        base: Id,
        #[serde(default)]
        name: Option<String>,
            },
            DetachNode => DetachNode {
        node: Id,
        #[serde(default)]
        name: Option<String>,
            },
            SetVariationStep => SetVariationStep {
        node: Id,
        step: u32,
        #[serde(default)]
        events: Option<Vec<NoteEventDto>>,
            },
            ForkNode => ForkNode {
        source: Id,
        #[serde(default)]
        name: Option<String>,
            },
            FreezeNode => FreezeNode {
        source: Id,
        #[serde(default)]
        name: Option<String>,
        start: i64,
        length: usize,
            },
            ExtractRhythm => ExtractRhythm {
        source: Id,
        #[serde(default)]
        name: Option<String>,
            },
            ExtractContour => ExtractContour {
        source: Id,
        #[serde(default)]
        name: Option<String>,
            },
            Wrap => Wrap {
        site: ChainSiteDto,
        transform: TransformOpDto,
        #[serde(default)]
        side: Vec<Id>,
        #[serde(default)]
        name: Option<String>,
            },
            Unwrap => Unwrap {
        site: ChainSiteDto,
        stage: Id,
            },
            ReorderChain => ReorderChain {
        site: ChainSiteDto,
        stage: Id,
        direction: i32,
            },
            ]
            custom_units []
            custom_structs []
            non_wire []
        },
        encode_score : ScoreEdit => |op| HostOp::Song(SongOp::Score(op)); {
            units [

            ]
            structs [
            CreateLane => CreateLane {
        name: String,
        rack: Id,
            },
            UpdateLane => UpdateLane {
        lane: Id,
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        voice: Option<VoiceSlotsDto>,
            },
            PlacedLane => PlacedLane {
        name: String,
        sound: PlacedSoundDto,
        length_steps: u32,
        #[serde(default)]
        events: Vec<NoteEventDto>,
        #[serde(default)]
        start_step: i32,
        #[serde(default)]
        duration_steps: Option<u32>,
        #[serde(default)]
        phase: ChoiceDto<PhaseMode>,
        #[serde(default)]
        voice: VoiceSlotsDto,
            },
            PlaceNode => PlaceNode {
        lane: Id,
        node: Id,
        start_step: i32,
        length_steps: u32,
        #[serde(default)]
        phase: ChoiceDto<PhaseMode>,
        #[serde(default)]
        offset_steps: i32,
        #[serde(default)]
        context: ContextModeDto,
        #[serde(default)]
        voice: VoiceSlotsDto,
            },
            SetException => SetException {
        placement: Id,
        step: u32,
        #[serde(default)]
        events: Option<Vec<NoteEventDto>>,
            },
            RenameLane => RenameLane {
        lane: Id,
        name: String,
            },
            ReorderLane => ReorderLane {
        lane: Id,
        target_index: usize,
            },
            DeleteLane => DeleteLane {
        lane: Id,
            },
            DeletePlacement => DeletePlacement {
        placement: Id,
            },
            DeleteSection => DeleteSection {
        section: Id,
            },
            CreateSection => CreateSection {
        name: String,
        start_step: u32,
        length_steps: u32,
            },
            PlaceSection => PlaceSection {
        section: Id,
        start_step: u32,
            },
            UnplaceSection => UnplaceSection {
        instance: Id,
            },
            MoveSectionInstance => MoveSectionInstance {
        instance: Id,
        start_step: u32,
            },
            RenameSection => RenameSection {
        section: Id,
        name: String,
            },
            ResizeSection => ResizeSection {
        section: Id,
        length_steps: u32,
            },
            SetSectionKey => SetSectionKey {
        section: Id,
        #[serde(default)]
        key: Option<KeyDto>,
            },
            SetSectionHarmony => SetSectionHarmony {
        section: Id,
        #[serde(default)]
        harmony: Option<Id>,
            },
            SetSectionTempo => SetSectionTempo {
        section: Id,
        #[serde(default)]
        bpm: Option<f64>,
            },
            SetSectionTimeSignature => SetSectionTimeSignature {
        section: Id,
        #[serde(default)]
        time_signature: Option<TimeSignatureDto>,
            },
            SetSectionFeel => SetSectionFeel {
        section: Id,
        #[serde(default)]
        amount: Option<f32>,
            },
            SetSectionValue => SetSectionValue {
        section: Id,
        address: ParamRefDto,
        #[serde(default)]
        value: Option<f32>,
            },
            SetInstanceConductor => SetInstanceConductor {
        instance: Id,
        conductor: ConductorSlotsDto,
            },
            SetInstanceValue => SetInstanceValue {
        instance: Id,
        address: ParamRefDto,
        #[serde(default)]
        value: Option<f32>,
            },
            SetSectionNodeOverride => SetSectionNodeOverride {
        section: Id,
        target: Id,
        #[serde(default)]
        replacement: Option<Id>,
            },
            SetInstanceNodeOverride => SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        #[serde(default)]
        replacement: Option<Id>,
            },
            CaptureSection => CaptureSection {
        section: Id,
        #[serde(default)]
        at_step: Option<u32>,
            },
            DetachSection => DetachSection {
        section: Id,
        #[serde(default)]
        at_step: Option<u32>,
            },
            OwnSectionBlock => OwnSectionBlock {
        #[serde(default)]
        placement: Option<Id>,
            },
            RevertSectionBlock => RevertSectionBlock {
        placement: Id,
            },
            SilenceLane => SilenceLane {
        lane: Id,
        start_step: u32,
        length_steps: u32,
        #[serde(default)]
        section: Option<Id>,
        #[serde(default)]
        instance: Option<Id>,
            },
            UpdatePlacement => UpdatePlacement {
        placement: Id,
        #[serde(default)]
        node: Option<Id>,
        #[serde(default)]
        start_step: Option<i32>,
        #[serde(default)]
        length_steps: Option<u32>,
        #[serde(default)]
        phase: Option<ChoiceDto<PhaseMode>>,
        #[serde(default)]
        offset_steps: Option<i32>,
        #[serde(default)]
        context: Option<ContextModeDto>,
        #[serde(default)]
        voice: Option<VoiceSlotsDto>,
            },
            SetTempo => SetTempo {
        bpm: f64,
            },
            SetTimeSignature => SetTimeSignature {
        time_signature: TimeSignatureDto,
            },
            SetBars => SetBars {
        bars: u32,
            },
            SetKey => SetKey {
        root_midi: u8,
        scale: Vec<i8>,
            },
            SetTitle => SetTitle {
        title: String,
            },
            SetTiming => SetTiming {
        #[serde(default)]
        launch: Option<BoundaryDto>,
        #[serde(default)]
        edits: Option<EditTimingDto>,
        #[serde(default)]
        late_tolerance_steps: Option<u32>,
            },
            SetSongHarmony => SetSongHarmony {
        #[serde(default)]
        node: Option<Id>,
            },
            SetSongFeel => SetSongFeel {
        #[serde(default)]
        amount: Option<f32>,
            },
            SetEndRule => SetEndRule {
        rule: ChoiceDto<EndRule>,
            },
            AddLaunchable => AddLaunchable {
        lane: Id,
        entry: LaunchableDto,
            },
            DropLaunchable => DropLaunchable {
        lane: Id,
        node: Id,
            },
            ]
            custom_units []
            custom_structs []
            non_wire [
                ScoreEdit::Gesture(_) => "Interactive score gesture is not a wire action",
            ]
        },
        encode_rack : RackOp => |op| HostOp::Song(SongOp::Rack(op)); {
            units [

            ]
            structs [
            CreateRack => CreateRack {
        name: String,
        role: ChoiceDto<RackRole>,
        #[serde(default)]
        sound: Option<SoundChoiceDto>,
            },
            SetRackPatch => SetRackPatch {
        rack: Id,
        patch: RackPatchDto,
            },
            RackAddModule => AddModule {
        rack: Id,
        zone: u16,
        kind: ChoiceDto<ModuleKindTag>,
        #[serde(default)]
        name: Option<String>,
            },
            RackRemoveModule => RemoveModule {
        rack: Id,
        zone: u16,
        module: u16,
            },
            RackRenameModule => RenameModule {
        rack: Id,
        zone: u16,
        module: u16,
        name: String,
            },
            RackSetModuleBypass => SetModuleBypass {
        rack: Id,
        zone: u16,
        module: u16,
        bypassed: bool,
            },
            RackConnectCable => ConnectCable {
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: ChoiceDto<InPort>,
        amount: f32,
            },
            RackDisconnectCable => DisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
            },
            RackPinControl => PinControl {
        rack: Id,
        pin: PanelPinDto,
            },
            RackUnpinControl => UnpinControl {
        rack: Id,
        index: usize,
            },
            RackAddModulator => AddModulator {
        rack: RackRefDto,
        kind: ChoiceDto<RackModKindTag>,
        #[serde(default)]
        name: Option<String>,
            },
            RackRemoveModulator => RemoveModulator {
        rack: RackRefDto,
        modulator: u16,
            },
            RackSetModulatorBypass => SetModulatorBypass {
        rack: RackRefDto,
        modulator: u16,
        bypassed: bool,
            },
            RackSetModulatorTriggerLane => SetModulatorTriggerLane {
        rack: RackRefDto,
        modulator: u16,
        lane: Option<Id>,
            },
            RackAddModLink => AddModLink {
        rack: RackRefDto,
        from_mod: u16,
        target: RackModTargetDto,
        amount: f32,
            },
            RackRemoveModLink => RemoveModLink {
        rack: RackRefDto,
        link: u16,
            },
            LoadPreset => LoadPreset {
        rack: Id,
        preset: String,
            },
            RenameRack => RenameRack {
        rack: Id,
        name: String,
            },
            DeleteRack => DeleteRack {
        rack: Id,
            },
            DeleteDuck => DeleteDuck {
        duck: Id,
            },
            UpdateDuck => UpdateDuck {
        duck: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        source_lane: Option<Id>,
        #[serde(default)]
        target: Option<RackRefDto>,
        #[serde(default)]
        depth: Option<f32>,
        #[serde(default)]
        recovery_ms: Option<f32>,
            },
            AddEffect => AddEffect {
        rack: RackRefDto,
        kind: String,
            },
            DeleteEffect => DeleteEffect {
        device: Id,
            },
            MoveEffect => MoveEffect {
        device: Id,
        rack: RackRefDto,
        position: usize,
            },
            SetEffectBypass => SetEffectBypass {
        device: Id,
        bypassed: bool,
            },
            RenameEffect => RenameEffect {
        device: Id,
        name: String,
            },
            SetRackOutput => SetRackOutput {
        rack: Id,
        output: RackRefDto,
            },
            SetRackSend => SetRackSend {
        rack: Id,
        target: Id,
        amount: Option<f32>,
            },
            SetFilterEnvSource => SetFilterEnvSource {
        device: Id,
        #[serde(default)]
        node: Option<Id>,
            },
            AddDuck => AddDuck {
        name: String,
        source_lane: Id,
        target: RackRefDto,
        depth: f32,
        recovery_ms: f32,
            },
            ZoneAdd => ZoneAdd {
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        midi: Option<u8>,
        #[serde(default)]
        sample_path: Option<String>,
            },
            ZoneDuplicate => ZoneDuplicate {
        #[serde(default)]
        rack: Option<Id>,
        #[serde(default)]
        name: Option<String>,
            },
            ZoneRemove => ZoneRemove {
        #[serde(default)]
        rack: Option<Id>,
            },
            ZoneSetSample => ZoneSetSample {
        #[serde(default)]
        rack: Option<Id>,
        path: String,
            },
            ZoneLoadPreset => ZoneLoadPreset {
        #[serde(default)]
        rack: Option<Id>,
        preset: String,
            },
            ZoneRename => ZoneRename {
        #[serde(default)]
        rack: Option<Id>,
        name: String,
            },
            ZoneSetRange => ZoneSetRange {
        #[serde(default)]
        rack: Option<Id>,
        low_midi: u8,
        high_midi: u8,
        #[serde(default)]
        root_midi: Option<u8>,
            },
            ZoneSetVelocity => ZoneSetVelocity {
        #[serde(default)]
        rack: Option<Id>,
        low_vel: f32,
        high_vel: f32,
            },
            ZoneSetChoke => ZoneSetChoke {
        #[serde(default)]
        rack: Option<Id>,
        choke_group: Option<u8>,
            },
            ZoneImportFolder => ZoneImportFolder {
        #[serde(default)]
        rack: Option<Id>,
        folder: String,
            },
            ]
            custom_units []
            custom_structs [
                RackSetZoneMuted { rack: Id, zone: u16, muted: bool } {
                    decode => HostOp::Song(SongOp::Rack(RackOp::set_zone_muted(rack, zone, muted))),
                    encode: RackOp::SetZoneSwitch { rack, zone, flag: MixFlag::Mute, intent: SwitchIntent::Set(muted) }
                        => ActionDto::RackSetZoneMuted { rack: *rack, zone: *zone, muted: *muted },
                },
                RackSetZoneSolo { rack: Id, zone: u16, solo: bool } {
                    decode => HostOp::Song(SongOp::Rack(RackOp::set_zone_solo(rack, zone, solo))),
                    encode: RackOp::SetZoneSwitch { rack, zone, flag: MixFlag::Solo, intent: SwitchIntent::Set(solo) }
                        => ActionDto::RackSetZoneSolo { rack: *rack, zone: *zone, solo: *solo },
                },
            ]
            non_wire [
                RackOp::SetZoneSwitch {
                    flag: MixFlag::Mute | MixFlag::Solo,
                    intent: SwitchIntent::Toggle,
                    ..
                }
                | RackOp::Bypass(_, _)
                | RackOp::InstallPreset { .. } => "Interactive rack op is not a wire action",
            ]
        },
        encode_sample : SampleSongOp => |op| HostOp::Song(SongOp::Sample(op)); {
            units [

            ]
            structs [
            SetSamplerRegion => SetSamplerRegion {
        rack: Id,
        zone: u16,
        module: u16,
        #[serde(default)]
        sample_start: Option<usize>,
        #[serde(default)]
        sample_end: Option<usize>,
        #[serde(default)]
        loop_mode: Option<ChoiceDto<SampleLoopMode>>,
        #[serde(default)]
        loop_start: Option<usize>,
        #[serde(default)]
        loop_end: Option<usize>,
        #[serde(default)]
        loop_xfade_ms: Option<f32>,
            },
            SetSamplerSlices => SetSamplerSlices {
        rack: Id,
        zone: u16,
        module: u16,
        slices: Vec<SampleSliceDto>,
            },
            SliceToRackKit => SliceToRackKit {
        rack: Id,
        zone: u16,
        module: u16,
        #[serde(default)]
        replace_existing: bool,
        #[serde(default)]
        create_node: bool,
        #[serde(default)]
        choke_group: Option<u8>,
        #[serde(default)]
        kit_name: Option<String>,
            },
            ProcessSample => ProcessSample {
        rack: Id,
        zone: u16,
        module: u16,
        edit: SampleEditOpDto,
            },
            ]
            custom_units []
            custom_structs []
            non_wire []
        },
        encode_param : ParamOp => |op| HostOp::Song(SongOp::Param(op)); {
            units [

            ]
            structs [
            SetParam => SetParam {
        address: ParamRefDto,
        value: f32,
            },
            DeleteModulation => DeleteModulation {
        modulation: Id,
            },
            AddModulation => AddModulation {
        name: String,
        target: ParamRefDto,
        node: Id,
            },
            KeepOverride => KeepOverride {
        #[serde(default)]
        lane: Option<Id>,
            },
            KeepRange => KeepRange {
        start_bar: usize,
        end_bar: usize,
            },
            SetMacro => SetMacro {
        index: u8,
        value: f32,
            },
            KeepLiveValue => KeepLiveValue {
        target: ParamRefDto,
        #[serde(default)]
        flatten: bool,
            },
            KeepAllLiveValues => KeepAllLiveValues {
        #[serde(default)]
        flatten: bool,
            },
            RenameMacro => RenameMacro {
        index: u8,
        name: String,
            },
            BindMacro => BindMacro {
        index: u8,
        target: ParamRefDto,
        min: f32,
        max: f32,
            },
            UnbindMacro => UnbindMacro {
        index: u8,
        #[serde(default)]
        binding: Option<usize>,
            },
            ClearMacro => ClearMacro {
        index: u8,
            },
            ]
            custom_units []
            custom_structs []
            non_wire [
                ParamOp::Hand(_) => "Interactive parameter gesture is not a wire action",
            ]
        },
        encode_history : HistoryStep => |op| HostOp::Song(SongOp::History(op)); {
            units [
            Undo => Undo,
            Redo => Redo,
            ]
            structs [

            ]
            custom_units []
            custom_structs []
            non_wire []
        },
        encode_hardware : HardwareOp => |op| HostOp::Hardware(op); {
            units [
            RestartAudio => RestartAudio,
            RescanAudio => RescanAudio,
            ToggleAudioRecord => ToggleAudioRecord,
            StopAudioRecord => StopAudioRecord,
            CancelAudioRecord => CancelAudioRecord,
            CycleInputMonitor => CycleInputMonitor,
            ]
            structs [
            SetMidiProfile => SetMidiProfile {
        profile: String,
            },
            SetMidiPadMode => SetMidiPadMode {
        mode: ChoiceDto<MidiPadMode>,
            },
            SetMidiPickup => SetMidiPickup {
        enabled: bool,
            },
            ConfigureAudioInput => ConfigureAudioInput {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_double_option"
        )]
        device: Option<Option<String>>,
        #[serde(default)]
        mode: Option<ChoiceDto<AudioInputMode>>,
        #[serde(default)]
        latency_ms: Option<f32>,
        #[serde(default)]
        monitor: Option<ChoiceDto<InputMonitorMode>>,
            },
            ]
            custom_units []
            custom_structs [
                StartAudioRecord {
                    #[serde(default)]
                    mode: Option<ChoiceDto<RecordingMode>>,
                    #[serde(default)]
                    target: Option<BounceTargetDto>,
                    #[serde(default)]
                    place_in_arrange: Option<bool>,
                    #[serde(default)]
                    bars: Option<usize>,
                    #[serde(default)]
                    name: Option<String>,
                } {
                    decode => HostOp::Hardware(HardwareOp::StartAudioRecord(StartRecordingOpts {
                        mode: ActionField::decode(mode)?,
                        target: ActionField::decode(target)?,
                        place_in_arrange,
                        bars,
                        name,
                    })),
                    encode: HardwareOp::StartAudioRecord(opts) => ActionDto::StartAudioRecord {
                        mode: ActionField::encode(&opts.mode),
                        target: ActionField::encode(&opts.target),
                        place_in_arrange: opts.place_in_arrange,
                        bars: opts.bars,
                        name: opts.name.clone(),
                    },
                },
            ]
            non_wire [
                HardwareOp::Midi(_) => "Raw MIDI events are not wire JSON actions",
            ]
        },
        encode_session : SessionOp => |op| HostOp::Session(op); {
            units [
            ReloadSamples => ReloadSamples,
            ReloadPresets => ReloadPresets,
            ReloadGrooveBank => ReloadGrooveBank,
            DiscardTake => DiscardTake,
            ]
            structs [
            LoadGrooveBank => LoadGrooveBank {
        path: PathBuf,
            },
            SaveBundle => SaveBundle {
        dir: PathBuf,
            },
            SavePreset => SavePreset {
        rack: Id,
        path: PathBuf,
            },
            Save => Save {
        path: PathBuf,
            },
            Load => Open {
        path: PathBuf,
            },
            ImportExternal => ImportExternal {
        path: PathBuf,
            },
            New => New {
        #[serde(default)]
        title: Option<String>,
            },
            Export => Export {
        path: PathBuf,
        #[serde(default)]
        bars: Option<u32>,
            },
            SaveTake => SaveTake {
        #[serde(default)]
        path: Option<PathBuf>,
            },
            LoadTake => LoadTake {
        path: PathBuf,
            },
            WriteSampleRiffMetadata => WriteSampleRiffMetadata {
        rack: Id,
        zone: u16,
        module: u16,
            },
            Bounce => Bounce {
        #[serde(default)]
        scope: Option<BounceScopeDto>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        create_lane: bool,
        #[serde(default)]
        target: Option<BounceTargetDto>,
            },
            ]
            custom_units []
            custom_structs []
            non_wire [
                SessionOp::WriteProjectCopy(_)
                | SessionOp::Recover { .. }
                | SessionOp::SupplyPresets(_)
                | SessionOp::FileSelection { .. }
                | SessionOp::Confirm(_)
                | SessionOp::Quit => "Internal session op is not a wire JSON action",
            ]
        },
    ]
}
