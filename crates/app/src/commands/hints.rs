//! Mode badges, contextual bimanual left-hand + mouse hints, and interactive tutorial steps.
use crate::commands::browser::{
    self as browser_keys, FileVerb, GrooveVerb, PickerVerb, PresetVerb, SampleVerb,
};
use crate::commands::dialog::{DialogAction, ProvenanceAction};
use crate::commands::performance::{self, JamVerb as Jam, LiveVerb as Live};
use crate::commands::{
    ConfirmVerb, FileHubExportVerb as Export, FileHubSaveVerb as Save, HelpVerb, InspectVerb,
    NormalScope, NormalVerb, PropertyVerb, SettingsVerb, ShortcutHint, ShortcutIndex,
    StudioCommand as Chord,
};
use crate::*;

/// Dynamic view flags that select contextual hint labels within a [`NormalScope`].
#[derive(Clone, Copy, Debug, Default)]
struct NormalHintFlags {
    recording: bool,
    marked_take: bool,
    take_armed: bool,
}

/// Only gesture descriptions and local editing protocols carry literal labels.
/// Bound commands are looked up in the same responder scope as the palette.
struct HintList {
    keys: ShortcutIndex,
    rows: Vec<(String, String)>,
}

impl HintList {
    fn new(keys: ShortcutIndex) -> Self {
        Self {
            keys,
            rows: Vec::new(),
        }
    }

    fn add(&mut self, label: impl Into<String>, description: impl Into<String>) {
        self.rows.push((label.into(), description.into()));
    }

    fn command(&mut self, verb: impl ShortcutHint, description: &str) {
        if let Some(label) = self.keys.hint(verb) {
            self.add(label, description);
        }
    }

    /// Each action in a group describes the key at the same position.
    /// Hide the whole row if any action is unavailable in this context.
    fn group<V: ShortcutHint, const N: usize>(&mut self, verbs: [V; N], description: &str) {
        let labels: Option<Vec<_>> = verbs.into_iter().map(|verb| self.keys.hint(verb)).collect();
        if let Some(labels) = labels {
            self.add(labels.join(" / "), description);
        }
    }

    fn gesture(&mut self, gesture: &str, verb: impl ShortcutHint, description: &str) {
        if let Some(label) = self.keys.hint(verb) {
            self.add(format!("{gesture} / {label}"), description);
        }
    }

    fn workspace(&mut self, scope: NormalScope, flags: NormalHintFlags) {
        use crate::commands::TargetVerb::*;
        use NormalVerb::*;
        match scope {
            NormalScope::ArrangePlacements => {
                self.add("Drag / Alt+Drag", "move / dup");
                self.command(ComposeOrCreate, "create");
                self.group([DuplicateOrDerive, DeleteOrClear], "dup / del");
                self.group([MuteOrBypass, SoloTarget], "mute / solo");
                self.command(RenameOrProperties, "edit sec/lane");
                self.command(AuditionTarget, "audition");
                self.command(FitFrameZoom, "fit song");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "lens / pie",
                );
            }
            NormalScope::ArrangeEvaluated => {
                self.gesture("Click", ActivateOrOpen, "provenance");
                self.group([MuteOrBypass, SoloTarget], "mute / solo");
                self.command(RenameOrProperties, "edit sec/lane");
                self.command(FitFrameZoom, "fit song");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "lens / pie",
                );
            }
            NormalScope::PatternNotes => {
                self.add("Click / Drag", "note / gate");
                self.add("Mid-Click", "Phrase Bloom");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.group([DuplicateOrDerive, DeleteOrClear], "fork / del");
                self.command(AuditionTarget, "audition");
                self.command(FitFrameZoom, "fit");
                self.command(OpenTargetPie, "note pie");
            }
            NormalScope::PatternValues => {
                self.add("Drag", "breakpoint");
                self.group([ExactValueEntry, ActivateOrOpen], "exact");
                self.group([ResetDefault, DeleteOrClear], "del point");
                self.group([DuplicateOrDerive, RenameOrProperties], "fork / edit");
                self.command(FitFrameZoom, "fit");
                self.command(OpenTargetPie, "pie");
            }
            NormalScope::PatternRhythm => {
                self.gesture("Click", DeleteOrClear, "toggle hit");
                self.group([DuplicateOrDerive, RenameOrProperties], "fork / edit");
                self.command(AuditionTarget, "audition");
                self.command(FitFrameZoom, "fit");
                self.command(OpenTargetPie, "pie");
            }
            NormalScope::PatternDerived | NormalScope::PatternGenerator => {
                self.add("Click source", "follow");
                self.command(MuteOrBypass, "bypass");
                self.group([DuplicateOrDerive, RenameOrProperties], "fork / edit");
                self.command(AuditionTarget, "audition");
                self.command(FitFrameZoom, "fit");
                self.command(OpenTargetPie, "pie");
            }
            NormalScope::DetailRackBus => {
                self.add("Drag", "knobs");
                self.command(ComposeOrCreate, "add FX/send/duck");
                self.group([MuteOrBypass, SoloTarget], "mute / solo");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(RenameOrProperties, "rename");
                self.command(DeleteOrClear, "remove item");
                self.command(OpenTargetPie, "bind pie");
            }
            NormalScope::DetailFilterEffect | NormalScope::DetailEffect => {
                self.add("Drag", "knobs / 2D plot");
                self.command(MuteOrBypass, "bypass");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(RenameOrProperties, "rename");
                self.command(DeleteContainer, "del FX");
                self.gesture("R-Click", OpenTargetPie, "bind pie");
            }
            NormalScope::DetailRackPanel => {
                self.add("Drag", "knobs / 2D plot");
                self.add("Shift+Drag", "10× fine");
                self.group([ComposeOrCreate, DeleteOrClear], "add / del mod");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(RenameOrProperties, "rename");
                self.command(AuditionTarget, "audition");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "tab / bind pie",
                );
            }
            NormalScope::DetailRackPatchbay => {
                self.add("Drag port", "patch cable");
                self.add("Drag knob", "cable amount");
                self.group([ComposeOrCreate, DeleteOrClear], "add mod / cut");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(AuditionTarget, "audition");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "tab / pie",
                );
            }
            NormalScope::DetailRackZones => {
                self.add("Drag", "knobs / 2D zones");
                self.group(
                    [ComposeOrCreate, DuplicateOrDerive, DeleteOrClear],
                    "add / dup / del zone",
                );
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(RenameOrProperties, "rename");
                self.command(AuditionTarget, "audition");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "tab / bind pie",
                );
            }
            NormalScope::Orbit => {
                self.add("Drag handle", "phase");
                self.add("Alt+Click", "reset phase");
                self.add("Click / Dbl", "select / material");
                self.gesture("R-Click", OpenTargetPie, "pie");
                self.add(DialogAction::Cancel.label(), "back");
            }
            NormalScope::Sample if flags.recording => {
                self.command(
                    OpenLeader(crate::RadialLeader::Transport),
                    "transport / rec pie",
                );
                self.command(Chord::PlayOrStopPreview, "stop & save");
                self.command(Chord::BrowseSamples, "browse samples");
            }
            NormalScope::Sample => {
                self.add("Drag", "flags / knobs");
                self.group([ComposeOrCreate, DeleteOrClear], "slice / del");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(RenameOrProperties, "rename slice");
                self.command(AuditionTarget, "audition");
                self.command(FitFrameZoom, "fit wave");
                self.command(OpenTargetPie, "sample pie");
            }
            NormalScope::Mixer => {
                self.add("Drag", "fader / pan / send");
                self.group([MuteOrBypass, SoloTarget], "mute / solo");
                self.command(ComposeOrCreate, "add FX/send/duck");
                self.group([ExactValueEntry, ResetDefault], "exact / unity");
                self.command(RenameOrProperties, "rename");
                self.group([DeleteOrClear, DeleteContainer], "del item / ch");
                self.gesture("R-Click", OpenTargetPie, "bind pie");
            }
            NormalScope::Macros => {
                self.add("Drag", "macro dial");
                self.command(ComposeOrCreate, "bind param");
                self.group([ExactValueEntry, ResetDefault], "exact / reset");
                self.command(RenameOrProperties, "rename");
                self.group([DeleteOrClear, DeleteContainer], "unbind / clear");
                self.gesture("R-Click", OpenTargetPie, "bind pie");
            }
            NormalScope::Bank => {
                self.gesture("Click", ActivateOrOpen, "launch / open");
                self.command(ComposeOrCreate, "create / add");
                self.group([MuteOrBypass, SoloTarget], "mute / solo");
                self.group(
                    [DuplicateOrDerive, RenameOrProperties, DeleteOrClear],
                    "fork / edit / rel",
                );
                self.command(AuditionTarget, "audition");
                self.command(OpenSearch, "filter");
                self.gesture("R-Click", OpenTargetPie, "pie");
            }
            NormalScope::Take => {
                if flags.marked_take {
                    self.command(ActivateOrOpen, "keep range");
                    self.add(DialogAction::Cancel.label(), "clear marks");
                } else {
                    self.gesture("Click", ActivateOrOpen, "select / keep");
                }
                self.add(
                    format!("{}Click", pointer::PerformanceOp::EXTEND_TAKE.prefix()),
                    "extend range",
                );
                self.command(Chord::SaveActive, "save take");
                self.group([DeleteOrClear, DeleteContainer], "clear / discard");
                self.command(
                    OpenLeader(crate::RadialLeader::Transport),
                    if flags.take_armed {
                        "take pie"
                    } else {
                        "arm take"
                    },
                );
                self.command(OpenTargetPie, "pie");
            }
            NormalScope::GraphSignal => {
                self.gesture("Dbl-Click", ActivateOrOpen, "open node");
                self.group([ComposeOrCreate, DeleteOrClear], "add / unlink cable");
                self.command(FitFrameZoom, "fit");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "comp / pie",
                );
            }
            NormalScope::GraphComposition => {
                self.gesture("Dbl-Click", ActivateOrOpen, "open node");
                self.group(
                    [ComposeOrCreate, MuteOrBypass, DeleteOrClear],
                    "wrap / byp / unwrap",
                );
                self.command(RenameOrProperties, "props");
                self.command(FitFrameZoom, "fit");
                self.group(
                    [OpenLeader(crate::RadialLeader::Lens), OpenTargetPie],
                    "signal / pie",
                );
            }
            NormalScope::DevicesAudio => {
                self.add("Click", "pick / run");
                self.command(RenameOrProperties, "rescan");
                self.command(OpenLeader(crate::RadialLeader::Lens), "MIDI tab");
                self.command(Chord::SaveActive, "save");
            }
            NormalScope::DevicesMidi => {
                self.add("Click", "pick / learn");
                self.group([ComposeOrCreate, DeleteOrClear], "add / del map");
                self.command(RenameOrProperties, "rescan");
                self.command(OpenLeader(crate::RadialLeader::Lens), "Audio tab");
                self.command(Chord::SaveActive, "save");
            }
            NormalScope::Global => {
                self.group(
                    [
                        Chord::GoDeck(DeckKind::Arrange),
                        Chord::GoDeck(DeckKind::Pattern),
                        Chord::GoDeck(DeckKind::Rack),
                        Chord::GoDeck(DeckKind::Mixer),
                        Chord::GoDeck(DeckKind::Sample),
                    ],
                    "decks",
                );
                self.command(CycleFocusNext, "next pane");
                self.group(
                    [
                        OpenTargetPie,
                        OpenLeader(crate::RadialLeader::Go),
                        OpenLeader(crate::RadialLeader::Transport),
                        OpenLeader(crate::RadialLeader::Window),
                        OpenLeader(crate::RadialLeader::Lens),
                    ],
                    "cursor pies",
                );
                self.command(Chord::OpenPalette, "palette");
                self.command(Chord::HELP, "help");
            }
        }
    }

    fn text(&mut self, description: &str, accept: &str, escape: &str) {
        self.add("type", description);
        self.add(DialogAction::Accept.label(), accept);
        self.add(crate::commands::clear_text_hint(), "clear");
        self.add(DialogAction::Cancel.label(), escape);
    }

    fn filter(&mut self, description: &str, select: &str, escape: &str) {
        self.add("type", description);
        self.add(DialogAction::rows(), select);
        self.add(DialogAction::Accept.label(), "apply filter");
        self.add(crate::commands::clear_text_hint(), "clear");
        self.add(DialogAction::Cancel.label(), escape);
    }

    fn properties(&mut self) {
        self.add("Click", "cycle / edit");
        self.group(
            [PropertyVerb::Adjust(-1), PropertyVerb::Adjust(1)],
            "adjust",
        );
        self.gesture("Alt-Click", PropertyVerb::ResetRow, "reset");
    }

    fn confirm(&mut self, choices: crate::confirmation::Choices) {
        for verb in [
            ConfirmVerb::SaveAndContinue,
            ConfirmVerb::Confirm,
            ConfirmVerb::Cancel,
        ] {
            if let Some(label) = choices.label(verb) {
                self.command(verb, &label.to_lowercase());
            }
        }
    }

    fn inspect(&mut self) {
        self.group([InspectVerb::ScrollUp, InspectVerb::ScrollDown], "scroll");
        self.command(InspectVerb::ReloadSamples, "reload samples");
        self.add(DialogAction::Cancel.label(), "back");
    }

    fn radial(&mut self, menu: &RadialMenuState) {
        match menu.leader().filter(|_| !menu.can_go_back()) {
            Some(leader @ (RadialLeader::Stage | RadialLeader::Interpolation)) => {
                if let Some(ring) = menu.active_ring() {
                    for petal in &ring.petals {
                        if let Some(tag) = petal.tag {
                            self.add(tag.to_string(), petal.label.clone());
                        }
                    }
                }
                self.add(
                    DialogAction::Cancel.label(),
                    if leader == RadialLeader::Stage {
                        "keep staging"
                    } else {
                        "cancel"
                    },
                );
            }
            Some(_) => {
                self.add("flick / [tag]", "choose");
                self.add(DialogAction::cycle(), "move");
                self.add(DialogAction::Cancel.label(), "close");
            }
            None => {
                self.add("flick / [tag]", "choose");
                self.add("Drag", "sculpt");
                self.add(
                    format!(
                        "{} / {}",
                        DialogAction::Reset.label(),
                        DialogAction::Exact.label()
                    ),
                    "reset / exact",
                );
                self.add("← Center / R-Click", "back");
                self.add(DialogAction::Cancel.label(), "close");
            }
        }
    }

    fn file_hub(&mut self, tab: FileHubTab, has_query: bool, editing: bool) {
        if editing {
            self.group([Export::AdjustOption(-1), Export::AdjustOption(1)], "cycle");
            self.group([Export::PrevRow, Export::NextRow], "row");
            self.command(Export::ActivateOrRender, "render");
            self.add(DialogAction::Cancel.label(), "browse");
            return;
        }
        match tab {
            FileHubTab::Save => {
                self.group([Save::PrevTab, Save::NextTab], "tab");
                self.group([Save::PrevRow, Save::NextRow], "select");
                self.command(Save::RunRow, "run");
                self.command(Save::EditPath, "edit path");
            }
            FileHubTab::Export => {
                self.group([Export::PrevTab, Export::NextTab], "tab");
                self.group([Export::PrevRow, Export::NextRow], "select");
                self.command(Export::EnterEditOrPath, "edit");
                self.command(Export::ActivateOrRender, "cycle/render");
            }
            FileHubTab::Quick | FileHubTab::Browse | FileHubTab::Import => {
                self.group([FileVerb::PreviousTab, FileVerb::NextTab], "tab");
                self.add(DialogAction::rows(), "select");
                self.command(
                    FileVerb::Open,
                    match tab {
                        FileHubTab::Quick => "open",
                        FileHubTab::Import => "import/dir",
                        _ => "open/dir",
                    },
                );
                self.command(FileVerb::Parent, "up");
                self.group([FileVerb::Home, FileVerb::Project], "home/proj");
                self.add(
                    DialogAction::Filter.label(),
                    if tab == FileHubTab::Quick {
                        "search all"
                    } else {
                        "filter"
                    },
                );
                self.command(FileVerb::Reload, "reload");
            }
        }
        self.add(format!("1–{}", FileHubTab::ALL.len()), "select tab");
        self.add(browser_keys::system_dialog_hint(), "Finder");
        self.add(browser_keys::play_hint(), "play/pause");
        self.add(
            DialogAction::Cancel.label(),
            if has_query { "clear filter" } else { "close" },
        );
    }

    fn jam(&mut self, lane_layer: bool, staging: bool, banks: usize) {
        if lane_layer {
            self.add(performance::parts(), "launch live override");
            self.add("lane key", "toggle override");
            self.add(Live::group(&[Live::Release, Live::Keep]), "release/keep");
            self.add("other keys", "close layer");
            self.add(DialogAction::Cancel.label(), "back");
            return;
        }
        self.add(performance::sections(KeyModifiers::NONE), "section");
        self.add(
            performance::lanes(KeyModifiers::NONE),
            if staging { "stage lane" } else { "lane" },
        );
        if banks > 1 {
            self.add(Jam::NextBank.label(), "bank");
        }
        if staging {
            self.add(Jam::Fire.label(), "fire staged");
            self.add(Jam::Play.label(), "play");
        } else {
            self.add(performance::notes(), "notes");
            self.add("Shift", "accent");
            self.add(Jam::octave_keys(), "octave");
            self.add(
                Live::group(&[Live::Mute, Live::Solo, Live::Release, Live::Keep]),
                "mute/solo/rel/keep",
            );
            self.add(Jam::CancelQueued.label(), "cancel queued");
        }
        self.add(Jam::Leave.label(), "leave");
    }
}

impl crate::state::OverlayStack {
    fn append_hints(
        &self,
        hints: &mut HintList,
        confirmation: Option<crate::confirmation::Choices>,
        sample_query: &str,
    ) -> bool {
        use crate::state::ActiveOverlay;
        let Some(top) = self.top() else {
            return false;
        };
        match top {
            ActiveOverlay::Confirm(_) => {
                if let Some(choices) = confirmation {
                    hints.confirm(choices);
                }
            }
            ActiveOverlay::ValueInput(_) => {
                hints.add(DialogAction::Accept.label(), "commit value");
                hints.add(DialogAction::Cancel.label(), "cancel");
                hints.add(crate::commands::clear_text_hint(), "clear");
            }
            ActiveOverlay::Radial(menu) => hints.radial(menu),
            ActiveOverlay::Properties(sheet) if sheet.is_chooser() => {
                for (tag, label) in crate::drafts::creation_hints() {
                    hints.add(tag.to_string(), label);
                }
                hints.add(DialogAction::rows(), "select");
                hints.add(DialogAction::Cancel.label(), "cancel");
            }
            ActiveOverlay::Properties(_) => {
                hints.add(DialogAction::Accept.label(), "accept field");
                hints.add(crate::commands::commit_entry_hint(), "commit");
                hints.add(DialogAction::rows(), "choose");
                hints.add(DialogAction::Filter.label(), "filter");
                hints.add(DialogAction::Back.label(), "back");
                hints.add(DialogAction::Cancel.label(), "cancel");
            }
            ActiveOverlay::Picker(picker) if picker.searching() => {
                hints.filter("filter", "select", "clear search")
            }
            ActiveOverlay::Picker(picker) => {
                hints.add(picker.choose_hint(), "choose");
                hints.add(DialogAction::rows(), "move");
                hints.add(DialogAction::Filter.label(), "filter");
                hints.command(PickerVerb::Audition, "audition");
                hints.add(
                    DialogAction::Cancel.label(),
                    if picker.query().is_empty() {
                        "back"
                    } else {
                        "clear filter"
                    },
                );
            }
            ActiveOverlay::Browser(b) if b.input.searching() => {
                hints.filter("filter", "select", "clear search")
            }
            ActiveOverlay::Browser(_) => {
                hints.add(DialogAction::rows(), "select");
                hints.add(DialogAction::Filter.label(), "filter");
                hints.command(SampleVerb::Audition, "audition");
                hints.add(DialogAction::Accept.label(), "choose");
                hints.group([SampleVerb::Reload, SampleVerb::Rescan], "reload/rescan");
                hints.add(
                    DialogAction::Cancel.label(),
                    if sample_query.is_empty() {
                        "back"
                    } else {
                        "clear filter"
                    },
                );
            }
            ActiveOverlay::PresetBrowser(p) if p.list.searching() => {
                hints.filter("filter presets", "preview", "cancel filter")
            }
            ActiveOverlay::PresetBrowser(p) => {
                hints.group(
                    [PresetVerb::PreviousCategory, PresetVerb::NextCategory],
                    "category",
                );
                hints.add(DialogAction::rows(), "live preview");
                hints.command(PresetVerb::Save, "save preset");
                hints.command(PresetVerb::Reload, "reload");
                hints.command(PresetVerb::Audition, "audition");
                hints.add(DialogAction::Filter.label(), "filter");
                hints.add(browser_keys::play_hint(), "play/pause");
                hints.add(DialogAction::Accept.label(), "load preset");
                hints.add(
                    DialogAction::Cancel.label(),
                    if p.list.query.is_empty() {
                        "restore"
                    } else {
                        "clear filter"
                    },
                );
            }
            ActiveOverlay::GrooveBrowser(g) if g.list.searching() => {
                hints.filter("filter grooves", "preview", "cancel filter")
            }
            ActiveOverlay::GrooveBrowser(g) => {
                hints.add(DialogAction::rows(), "live preview");
                hints.add(DialogAction::Filter.label(), "filter");
                hints.command(GrooveVerb::Fork, "fork pattern");
                hints.command(GrooveVerb::Save, "save groove");
                hints.command(GrooveVerb::LoadBank, "load bank");
                hints.add(browser_keys::play_hint(), "play/pause");
                hints.add(DialogAction::Accept.label(), "load groove");
                hints.add(
                    DialogAction::Cancel.label(),
                    if g.list.query.is_empty() {
                        "restore"
                    } else {
                        "clear filter"
                    },
                );
            }
            ActiveOverlay::SongProperties(sp) if sp.editing_title() => {
                hints.text("song title", "rename", "cancel")
            }
            ActiveOverlay::SongProperties(_) => {
                hints.properties();
                hints.command(Chord::Undo, "undo");
                hints.add(DialogAction::Cancel.label(), "close");
            }
            ActiveOverlay::Palette(_) => {
                hints.add("type", "fuzzy search");
                hints.add(DialogAction::cycle(), "select");
                hints.add(DialogAction::Accept.label(), "run");
                hints.add(crate::commands::clear_text_hint(), "clear");
                hints.add(DialogAction::Cancel.label(), "close");
            }
            ActiveOverlay::Search { .. } => {
                hints.add("type", "filter");
                hints.add(DialogAction::rows(), "select");
                hints.add(DialogAction::Accept.label(), "keep");
                hints.add(DialogAction::Cancel.label(), "clear");
            }
            ActiveOverlay::ArrangementInspect => {
                hints.rows.extend(
                    ProvenanceAction::hints().map(|(label, text)| (label, text.to_owned())),
                );
            }
            ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            } if self.help().searching() => hints.filter("filter help", "scroll", "clear search"),
            ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            } => {
                hints.group([HelpVerb::PrevTab, HelpVerb::NextTab], "tab");
                hints.group([HelpVerb::ScrollUp, HelpVerb::ScrollDown], "scroll");
                hints.command(HelpVerb::StartSearch, "search");
                hints.add(
                    DialogAction::Cancel.label(),
                    if self.help().query().is_empty() {
                        "close"
                    } else {
                        "clear filter"
                    },
                );
            }
            ActiveOverlay::Settings if self.settings().editing().is_some() => {
                hints.text("folder path", "add dir", "cancel")
            }
            ActiveOverlay::Settings => {
                hints.properties();
                hints.group(
                    [SettingsVerb::AddDir, SettingsVerb::RemoveDir],
                    "add/del dir",
                );
                hints.command(SettingsVerb::PickFolderDialog, "Finder");
                hints.command(Chord::SaveConfig, "save");
                hints.add(DialogAction::Cancel.label(), "close");
            }
            ActiveOverlay::FileHub(h) if h.input.searching() => {
                hints.filter("filter", "select", "clear search")
            }
            ActiveOverlay::FileHub(h) if h.editing_field.is_some() => {
                hints.text("path", "apply path", "cancel")
            }
            ActiveOverlay::FileHub(h) => {
                hints.file_hub(h.tab, !h.query.is_empty(), h.editing_export)
            }
            ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                ..
            } => hints.inspect(),
        }
        true
    }
}

impl crate::Editor {
    pub(crate) fn mode_name(&self, composing: bool) -> &'static str {
        use crate::state::{ActiveOverlay, WorkspaceMode};
        match self.overlays().top() {
            Some(ActiveOverlay::Confirm(_)) => "CONFIRM",
            Some(ActiveOverlay::ValueInput(_)) => "VALUE ENTRY",
            Some(ActiveOverlay::Radial(r)) => r.mode_name(),
            Some(ActiveOverlay::Picker(_)) => "PICK",
            Some(ActiveOverlay::Properties(sheet)) => sheet.mode_name(),
            Some(ActiveOverlay::Browser(_)) => "SAMPLES",
            Some(ActiveOverlay::PresetBrowser(_)) => "PRESETS",
            Some(ActiveOverlay::GrooveBrowser(_)) => "FILTER GROOVES",
            Some(ActiveOverlay::SongProperties(_)) => "SONG PROPS",
            Some(ActiveOverlay::Palette(_)) => "PALETTE",
            Some(ActiveOverlay::Search { .. }) => "SEARCH",
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => "HELP",
            Some(ActiveOverlay::Settings) => "SETTINGS",
            Some(ActiveOverlay::FileHub(h)) if h.editing_export => "FILES · EDIT",
            Some(ActiveOverlay::FileHub(_)) => "FILES",
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Inspect,
                ..
            }) => "INSPECT",
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Assets,
                ..
            }) => "ASSETS",
            Some(ActiveOverlay::ArrangementInspect) => "EVENT PROVENANCE",
            None => match self.input().mode() {
                WorkspaceMode::Normal if composing => "COMPOSE",
                WorkspaceMode::Normal => "STUDIO",
                WorkspaceMode::Jam => "JAM",
            },
        }
    }

    pub(crate) fn mode_badge_tone(
        &self,
        mode: crate::view::UiModeKind,
    ) -> crate::view::ChromeModeBadgeTone {
        use crate::radial::RadialLeader;
        use crate::state::ActiveOverlay;
        use crate::view::{ChromeModeBadgeTone, UiModeKind};

        match mode {
            UiModeKind::Jam => ChromeModeBadgeTone::Jam,
            UiModeKind::Compose => ChromeModeBadgeTone::Edit,
            UiModeKind::Normal | UiModeKind::Overlay => match self.overlays().top() {
                Some(ActiveOverlay::ValueInput(_)) => ChromeModeBadgeTone::ValueEntry,
                Some(ActiveOverlay::Radial(r)) if r.leader() == Some(RadialLeader::Stage) => {
                    ChromeModeBadgeTone::Stage
                }
                Some(
                    ActiveOverlay::Palette(_)
                    | ActiveOverlay::PresetBrowser(_)
                    | ActiveOverlay::SongProperties(_)
                    | ActiveOverlay::Search { .. },
                ) => ChromeModeBadgeTone::CommandModal,
                _ => ChromeModeBadgeTone::Focus,
            },
        }
    }
}

/// Derive the displayed shortcut badge for a confirmation button directly from
/// `CONFIRM_BINDINGS` so button keycaps never drift from active key dispatch.
pub(crate) fn confirm_button_shortcut(verb: ConfirmVerb, accepts_default: bool) -> String {
    let primary_key = |target: ConfirmVerb| {
        super::bindings::CONFIRM_BINDINGS
            .iter()
            .find(|b| b.verb == target)
            .map(|b| super::shortcuts::key_label(b.key, crate::KeyModifiers::NONE))
    };
    let primary = primary_key(verb).unwrap_or_default();
    if accepts_default {
        if let Some(accept) = primary_key(ConfirmVerb::AcceptDefault) {
            if !primary.is_empty() && primary != accept {
                return format!("{primary}/{accept}");
            }
            return accept;
        }
    }
    primary
}

impl super::CommandView<'_> {
    pub fn hints(&self) -> Vec<(String, String)> {
        use crate::state::WorkspaceMode;
        let mut hints = HintList::new(self.binding_hints());
        if self.editor.overlays().append_hints(
            &mut hints,
            self.editor
                .overlays()
                .confirm_choices(self.playback.document(), self.playback.takes()),
            self.assets.sample_query(),
        ) {
            return hints.rows;
        }
        match self.editor.input().mode() {
            WorkspaceMode::Jam => hints.jam(
                self.editor.input().lane_layer().is_some(),
                self.playback.stage().is_active(),
                performance::PerformanceBank::count_for(self.playback.document().project()),
            ),
            WorkspaceMode::Normal if self.bindings.composing() => {
                for (keys, label) in hints.keys.bloom_hints() {
                    hints.add(keys, label);
                }
            }
            WorkspaceMode::Normal if self.playback.stage().is_active() => {
                hints.add(Live::Stage.label(), "finish staging");
                hints.command(Chord::Undo, "pop");
                hints.add(DialogAction::Cancel.label(), "discard");
                hints.add(
                    Live::group(&[Live::Mute, Live::Solo, Live::Release]),
                    "stage lane",
                );
                hints.add(performance::sections(KeyModifiers::ALT), "stage section");
            }
            WorkspaceMode::Normal => hints.workspace(
                self.bindings.scope,
                NormalHintFlags {
                    recording: self.capture.recording().is_active(),
                    marked_take: self.playback.takes().mark_range().is_some(),
                    take_armed: self.playback.takes().is_armed(),
                },
            ),
        }
        hints.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Lane, Project, Section};
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn jam_hints_and_hud_surface_tab_bank_only_when_exceeding_ten_lanes_or_sections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.json");
        let snap = AudioSnapshot::default();

        let mut app = App::new_in_memory(Project::demo(), path.clone()).unwrap();
        assert!(app.document().project().lanes.len() <= LANE_KEYS.len());
        assert!(app.document().project().sections.len() <= SECTION_KEYS.len());
        app.press_keys(["Ctrl+j"]).unwrap();
        assert!(
            !app.commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Jam hints must omit Tab bank when lanes and sections fit in one bank"
        );
        app.live(crate::LiveOp::Stage).unwrap();
        assert!(
            !app.commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Staged Jam hints must omit Tab bank when lanes and sections fit in one bank"
        );
        app.live(crate::LiveOp::FinishStaging {
            choice: crate::StageChoice::Discard,
        })
        .unwrap();
        let hud = app.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud.bank, 0);
        assert_eq!(hud.bank_count, 1);

        let mut project_lanes = Project::demo();
        let mut next_id = project_lanes.max_id() + 1;
        let rack_id = project_lanes.racks[0].id;
        while project_lanes.lanes.len() < 11 {
            let n = project_lanes.lanes.len() + 1;
            project_lanes
                .lanes
                .push(Lane::new(next_id, format!("Extra Lane {n}"), rack_id));
            next_id += 1;
        }
        let mut app_lanes = App::new_in_memory(project_lanes, path.clone()).unwrap();
        app_lanes.press_keys(["Ctrl+j"]).unwrap();
        assert!(
            app_lanes
                .commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Jam hints must surface Tab bank when lanes exceed 10"
        );
        app_lanes.live(crate::LiveOp::Stage).unwrap();
        assert!(
            app_lanes
                .commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Staged Jam hints must surface Tab bank when lanes exceed 10"
        );
        app_lanes
            .live(crate::LiveOp::FinishStaging {
                choice: crate::StageChoice::Discard,
            })
            .unwrap();
        let hud1 = app_lanes.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud1.bank, 0);
        assert_eq!(hud1.bank_count, 2);
        app_lanes
            .key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        let hud2 = app_lanes.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud2.bank, 1);
        assert_eq!(hud2.bank_count, 2);
        assert_eq!(hud2.lanes.len(), 1);
        assert_eq!(hud2.lanes[0].0, 'q');
        assert_eq!(hud2.lanes[0].1, "Extra Lane 11");

        let mut project_secs = Project::demo();
        let mut next_id = project_secs.max_id() + 1;
        let song_end = project_secs.arrangement_steps() as u32;
        while project_secs.sections.len() < 11 {
            let n = project_secs.sections.len() + 1;
            project_secs
                .sections
                .push(Section::new(next_id, format!("Sec {n}"), 16));
            project_secs.instances.push(SectionInstance::new(
                next_id + 1,
                next_id,
                song_end + (n as u32 - 3) * 16,
            ));
            project_secs.bars = (project_secs.bars.get() + 1).try_into().unwrap();
            next_id += 2;
        }
        let mut app_secs = App::new_in_memory(project_secs, path).unwrap();
        app_secs.press_keys(["Ctrl+j"]).unwrap();
        assert!(
            app_secs
                .commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Jam hints must surface Tab bank when sections exceed 10"
        );
        app_secs
            .key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        let hud_sec2 = app_secs.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud_sec2.bank, 1);
        assert_eq!(hud_sec2.bank_count, 2);
        assert_eq!(hud_sec2.sections.len(), 1);
        assert_eq!(hud_sec2.sections[0].0, '1');
        assert_eq!(hud_sec2.sections[0].1, "Sec 11");
    }

    #[test]
    fn pick_mode_audition_hint_is_gated_by_picker_purpose() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("/tmp/pick-hint.json")).unwrap();
        let lane_id = app.document().project().lanes[0].id;
        let pl_id = app.document().project().lanes[0].placements[0].id;

        app.studio(crate::StudioCommand::SetPlacementContext(pl_id))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        assert!(
            !app.commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "A" && d == "audition"),
            "Placement context picker must not advertise audition"
        );
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        app.pointer_score(crate::pointer::ScoreOp::OpenLaneReplaceRack { lane_id })
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        assert!(
            app.commands()
                .hints()
                .iter()
                .any(|(k, d)| k == "A" && d == "audition"),
            "Rack picker must advertise audition"
        );
    }

    #[test]
    fn workspace_hints_advertise_modeless_studio_controls() {
        let app = App::new_in_memory(Project::demo(), "hints.json".into()).unwrap();
        for &scope in NormalScope::ALL {
            let mut hints = HintList::new(app.commands().binding_hints());
            hints.workspace(scope, NormalHintFlags::default());
            assert!(!hints.rows.is_empty());
            for (keys, desc) in hints.rows {
                assert!(
                    !keys.contains("hjkl")
                        && !keys.contains("j/k")
                        && !keys.contains("h/l")
                        && !keys.contains(';'),
                    "Scope {scope:?} hint ({keys:?}, {desc:?}) must stay pointer- and chord-driven"
                );
                assert_ne!(
                    desc, "edit",
                    "Scope {scope:?} hint ({keys:?}, {desc:?}) must remain modeless"
                );
            }
        }
    }
}
