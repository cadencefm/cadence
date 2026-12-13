use crate::controller::dispatch::SelectionEdit;
use crate::*;
pub(crate) mod arrangement;
mod authoring;
pub(crate) mod browser;
pub(in crate::controller) mod control;
pub(crate) mod editing;
pub(crate) mod file_hub;
pub(crate) mod groove_browser;
pub(crate) mod input;
mod links;
mod macros;
pub(crate) mod navigation;
pub mod phrase_bloom;
pub(crate) mod picker;
pub mod pointer;
pub(crate) mod preset_browser;
pub mod rack;
pub mod radial;
pub(crate) mod sample_deck;
pub mod selection;
pub(crate) mod song_props;
pub(crate) mod value_editor;
pub(in crate::controller) mod verbs;
pub(crate) mod workspace;
pub(crate) mod zones;

mod owner;
pub use owner::Editor;
pub(super) use owner::SuspendedView;

pub(in crate::controller) enum RowAction {
    Open,
    Reset,
    Click(i8),
    Drag(i8),
}

/// An input responder may finish its local interaction or select a typed
/// operation. It never receives a mutable performance, document or host.
pub(in crate::controller) enum Reply {
    Done,
    Target(commands::TargetVerb, KeyModifiers),
    Back,
    RadialTarget,
    NoteEntry(Id, usize, radial::NoteSculptField),
    BindRing(ParamRef, String),
    Petal(RadialCommand),
    Radial(RadialTarget, RadialOrigin),
    Unlearn,
    LeaveFollow(Option<String>),
    Seek(u32),
    ScrollDevices(isize),
    ReleaseNotes,
    PresentSheet(Box<PropertySheet>),
    SubmitSheet(Box<crate::controller::dispatch::authoring::Submission>),
    ChooseFolder,
    SampleFolder(PathBuf),
    Card(state::CardMove),
    Zoom(workspace::Zoom),
    ReplaceLaneRack(Id),
    AssignMacro(u8),
    MacroPosition {
        index: u8,
        value: f32,
    },
    Scrub {
        index: usize,
        norm: f32,
    },
    Message(String),
    Command(Command),
    Visit(workspace::Visit),
    ControlVisit(workspace::Visit, ParamRef),
    Offer(Box<picker::Picker>),
    Audition(AuditionRequest),
    Select(SelectionEdit),
    Clipboard(clipboard::ClipboardOp),
    LaunchPart(usize),
    ActivateMacro,
    SelectDevice {
        row: devices::Row,
        activate: bool,
    },
    KeepMarkedTake,
    Control(usize, RowAction),
    OpenCurrent,
    Browse(browser::BrowserTarget),
    OpenParameter(ParamRef),
    Prompt(Box<value_editor::ValueInput>, String),
    SubmitField,
    Dismiss,
    Jam(bool),
    JamNote {
        key: char,
        midi: u8,
        velocity: f32,
        sustain: bool,
    },
    FireStage,
    ClearLaneFlag(crate::live_session::MixFlag),
    Palette,
    Help(Option<HelpTab>, usize),
    ResetPickup(&'static str),
    Presets(Option<Id>),
    Grooves(Option<Id>),
    SaveProject,
    NewProject,
    ReviewStage,
    Learn(Option<ParamRef>),
    MidiRecord,
    SaveGroove(Option<Id>),
    InstallPreset(Id, Box<cadence_core::presets::RackPreset>),
    Preview,
    KeepTrial(String),
    SelectSample {
        request: crate::controller::dispatch::playback::assets::SampleRequest,
        accept: bool,
    },
    SampleIntent(crate::controller::dispatch::playback::assets::SampleIntent),
    Picked(Box<picker::Pick>),
    PickerCancelled(&'static str),
    Device(devices::DeviceChoice),
    ZoneEdit(Id, u16, zones::ZoneEdit),
    ZoneAddition(Id, zones::ZoneAddition),
    SampleCommand(cadence_core::rack::ModuleSampleKey, SampleCommand),
    Devices {
        tab: DevicesTab,
        open: bool,
    },
    Hub(FileHubTarget),
    File(file_hub::Operation),
    Files(file_hub::Navigation),
    Setting(preferences::Change),
    SettingsFolder(SettingsDirKind),
    ResetConfig,
    CyclePicker,
    Quit,
    Timing(TimingChange),
    LatencyTrim(f32),
    SampleEdit(sample_deck::SampleEdit),
    SampleSetting(workspace::SampleSetting),
    SampleSeek {
        frame: usize,
        frames: usize,
    },
    ExportGroove(document::GrooveExport),
}

impl Reply {
    pub(in crate::controller) fn command(value: impl Into<Command>) -> Self {
        Self::Command(value.into())
    }
}

impl Editor {
    pub fn show_help(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            })
        )
    }
    pub fn show_settings(&self) -> bool {
        matches!(self.overlays().top(), Some(ActiveOverlay::Settings))
    }
    #[inline]
    pub fn is_normal(&self) -> bool {
        self.overlays().is_empty() && self.input().mode() == WorkspaceMode::Normal
    }
    #[inline]
    pub fn show_inspection(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn show_assets(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn is_transport_prefix(&self) -> bool {
        self.overlays()
            .radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Transport))
    }
    pub fn is_window_prefix(&self) -> bool {
        self.overlays()
            .radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Window))
    }
    pub fn deck_active(&self) -> bool {
        self.workspace().deck_visible() && self.workspace().detail() != Detail::None
    }
    /// Whether the Take deck currently has focus.
    pub fn take_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Take)
    }
    /// Whether the Relationship / Patchbay Graph deck currently has focus.
    pub fn graph_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Graph)
    }
    /// Whether the Assignable Project Macros deck currently has focus.
    pub fn macros_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Macros)
    }

    pub fn deck_focused(&self) -> bool {
        self.workspace()
            .layout()
            .focused()
            .is_some_and(|d| d.kind.is_object())
    }
    pub fn detail_rack(&self) -> Option<RackRef> {
        match self.workspace().detail() {
            Detail::Rack(r) => Some(r),
            _ => None,
        }
    }
    pub fn visible_nodes<'a>(
        &'a self,
        project: &'a Project,
    ) -> impl Iterator<Item = &'a Node> + 'a {
        self.overlays()
            .search_query()
            .unwrap_or_else(|| self.workspace().bank().query())
            .visible_nodes(project)
    }
}
