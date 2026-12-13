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

    fn file_hub(
        &mut self,
        tab: FileHubTab,
        has_query: bool,
        editing: bool,
        save_row: Option<crate::file_hub::SaveRow>,
        export_row: Option<crate::file_hub::ExportRow>,
    ) {
        if editing {
            self.group([Export::AdjustOption(-1), Export::AdjustOption(1)], "cycle");
            self.group(
                [
                    Export::AdjustCustomBars(-Export::CUSTOM_BAR_STEP),
                    Export::AdjustCustomBars(Export::CUSTOM_BAR_STEP),
                ],
                "bars",
            );
            self.group([Export::PrevRow, Export::NextRow], "row");
            self.command(
                Export::ActivateOrRender,
                match export_row {
                    Some(crate::file_hub::ExportRow::RenderNow) => "render",
                    Some(crate::file_hub::ExportRow::OutputPath) => "edit path",
                    _ => "cycle",
                },
            );
            self.add(DialogAction::Cancel.label(), "browse");
            return;
        }
        match tab {
            FileHubTab::Save => {
                self.group([Save::PrevTab, Save::NextTab], "tab");
                self.group([Save::PrevRow, Save::NextRow], "select");
                self.command(Save::RunRow, "run");
                if save_row != Some(crate::file_hub::SaveRow::Project) {
                    self.command(Save::EditPath, "edit path");
                }
            }
            FileHubTab::Export => {
                self.group([Export::PrevTab, Export::NextTab], "tab");
                self.group([Export::PrevRow, Export::NextRow], "select");
                if export_row != Some(crate::file_hub::ExportRow::RenderNow) {
                    self.command(Export::EnterEditOrPath, "edit");
                }
                self.command(
                    Export::ActivateOrRender,
                    match export_row {
                        Some(crate::file_hub::ExportRow::RenderNow) => "render",
                        Some(crate::file_hub::ExportRow::OutputPath) => "edit path",
                        _ => "cycle",
                    },
                );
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
        config: &cadence_core::config::UserConfig,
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
            ActiveOverlay::Properties(sheet) => {
                let (is_list, searchable, searching) = sheet.hint_state();
                if searching {
                    hints.filter("filter", "accept", "clear search");
                } else {
                    hints.add(DialogAction::Accept.label(), "accept field");
                    hints.add(crate::commands::commit_entry_hint(), "commit");
                    if is_list {
                        hints.add(DialogAction::rows(), "choose");
                    }
                    if searchable {
                        hints.add(DialogAction::Filter.label(), "filter");
                    }
                    hints.add(DialogAction::Back.label(), "back");
                    hints.add(DialogAction::Cancel.label(), "cancel");
                }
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
            ActiveOverlay::SongProperties(sp) => {
                match sp.row() {
                    crate::SongPropRow::Title => {
                        hints.gesture("Click", PropertyVerb::ActivateRow, "edit title");
                    }
                    row => {
                        hints.properties();
                        if row == crate::SongPropRow::LaunchQuantize {
                            hints.command(PropertyVerb::PickCycleBoundary, "cycle boundary");
                        }
                    }
                }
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
                let action = if self
                    .settings()
                    .editing()
                    .is_some_and(|d| d.replace.is_some())
                {
                    "save dir"
                } else {
                    "add dir"
                };
                hints.text("folder path", action, "cancel")
            }
            ActiveOverlay::Settings => {
                use crate::state::{SettingsCoreRow, SettingsRowTarget};
                match self.settings().selected_row(config) {
                    Some(SettingsRowTarget::Core(row)) => {
                        hints.properties();
                        if row == SettingsCoreRow::LaunchQuantize {
                            hints.command(PropertyVerb::PickCycleBoundary, "cycle boundary");
                        }
                        hints.command(SettingsVerb::AddDir, "add dir");
                    }
                    Some(SettingsRowTarget::AddDir(_)) => {
                        hints.gesture("Click", PropertyVerb::ActivateRow, "add dir");
                        hints.command(SettingsVerb::PickFolderDialog, "Finder");
                    }
                    Some(SettingsRowTarget::DirEntry(_, _)) => {
                        hints.gesture("Click", PropertyVerb::ActivateRow, "edit dir");
                        hints.command(SettingsVerb::RemoveDir, "remove dir");
                        hints.command(SettingsVerb::AddDir, "add dir");
                        hints.command(SettingsVerb::PickFolderDialog, "Finder");
                    }
                    None => hints.properties(),
                }
                hints.command(Chord::SaveConfig, "save");
                hints.command(SettingsVerb::ResetConfig, "defaults");
                hints.add(DialogAction::Cancel.label(), "close");
            }
            ActiveOverlay::FileHub(h) if h.input.searching() => {
                hints.filter("filter", "select", "clear search")
            }
            ActiveOverlay::FileHub(h) if h.editing_field.is_some() => {
                hints.text("path", "apply path", "cancel")
            }
            ActiveOverlay::FileHub(h) => hints.file_hub(
                h.tab,
                !h.query.is_empty(),
                h.editing_export,
                h.save_row(),
                h.export_row(),
            ),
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
            self.config,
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
        assert_eq!(hud2.lanes[0].key, 'q');
        assert_eq!(hud2.lanes[0].name, "Extra Lane 11");
        assert_eq!(hud2.lanes[0].lane_index, 10);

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

    #[test]
    fn lowercase_a_auditions_in_preset_browser_and_audition_picker() {
        let mut app = App::new_in_memory(Project::demo(), "audition.json".into()).unwrap();
        let lane_id = app.document().project().lanes[0].id;
        let rack_id = app.document().project().lanes[0].rack;

        // Preset browser responds to lowercase `a` as Audition (without closing or erroring).
        app.studio(crate::StudioCommand::BrowsePresets(Some(rack_id)))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "PRESETS");
        let out = app
            .key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE))
            .unwrap();
        assert!(
            out.audition.is_some(),
            "lowercase 'a' in Preset Browser must trigger audition"
        );
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // Audition picker responds to lowercase `a` as Audition.
        app.pointer_score(crate::pointer::ScoreOp::OpenLaneReplaceRack { lane_id })
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        let out = app
            .key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE))
            .unwrap();
        assert!(
            out.audition.is_some(),
            "lowercase 'a' in Audition Picker must trigger audition"
        );
    }

    #[test]
    fn property_sheet_text_fields_accept_slash_and_scope_hints_by_field_type() {
        let mut app = App::new_in_memory(Project::demo(), "draft-hints.json".into()).unwrap();
        let sec_id = app.document().project().sections[0].id;
        app.studio(crate::StudioCommand::Workflow(
            crate::WorkflowKind::EditSection(sec_id),
        ))
        .unwrap();

        // Name is a plain Text field: must omit `/ filter` and `↑/↓ choose`, and typing `/` inserts literal `/`.
        let hints = app.commands().hints();
        assert!(
            !hints.iter().any(|(_, d)| d == "filter" || d == "choose"),
            "Plain text draft field must omit filter/choose hints, got: {hints:?}"
        );
        app.key(KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE))
            .unwrap();
        app.key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE))
            .unwrap();
        app.key(KeyEvent::new(KeyCode::Char('4'), KeyModifiers::NONE))
            .unwrap();
        let snap = AudioSnapshot::default();
        let frame = app.frame_view(&snap, "");
        let Some(crate::view::OverlayView::Authoring(draft)) = frame.overlay else {
            panic!("expected Authoring overlay");
        };
        assert_eq!(draft.text, "3/4");
        assert!(
            !draft.searching,
            "typing '/' in a text field must not enter search mode"
        );
        assert_eq!(draft.hints, hints);

        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // Open a workflow sheet with a searchable reference field (`Place`: Lane -> Reference).
        app.studio(crate::StudioCommand::Workflow(crate::WorkflowKind::Place))
            .unwrap();
        let hints_ref = app.commands().hints();
        assert!(
            hints_ref.iter().any(|(k, d)| k == "/" && d == "filter")
                && hints_ref.iter().any(|(_, d)| d == "choose"),
            "Searchable reference field must advertise filter and choose hints, got: {hints_ref:?}"
        );
        app.key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE))
            .unwrap();
        let hints_search = app.commands().hints();
        assert!(
            hints_search
                .iter()
                .any(|(k, d)| k == "type" && d == "filter")
                && hints_search.iter().any(|(_, d)| d == "clear search"),
            "Active search mode in draft must show filter hints, got: {hints_search:?}"
        );
    }

    #[test]
    fn settings_hints_match_row_kind_and_dir_entry_edits_inline_instead_of_saving() {
        let mut app = App::new_in_memory(Project::demo(), "settings-hints.json".into()).unwrap();
        app.studio(crate::StudioCommand::OpenSettings).unwrap();
        assert_eq!(app.bindings().mode_name(), "SETTINGS");

        // Row 0 is a Core row.
        let core_hints = app.commands().hints();
        assert!(
            core_hints.iter().any(|(_, d)| d == "adjust")
                && !core_hints.iter().any(|(_, d)| d == "remove dir"),
            "Core row hints must advertise adjust and omit remove dir: {core_hints:?}"
        );

        // Walk down to the AddDir row for Samples and add a directory via the UI.
        let snap = AudioSnapshot::default();
        let rows = match app.frame_view(&snap, "").overlay {
            Some(crate::view::OverlayView::Settings(sv)) => sv.rows,
            other => panic!("expected Settings overlay, got {other:?}"),
        };
        let add_idx = rows
            .iter()
            .position(|r| r.label == "Sample Directories")
            .expect("Sample Directories row");

        for _ in 0..add_idx {
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
                .unwrap();
        }
        let add_hints = app.commands().hints();
        assert!(
            add_hints.iter().any(|(_, d)| d == "add dir")
                && add_hints.iter().any(|(_, d)| d == "Finder")
                && !add_hints.iter().any(|(_, d)| d == "adjust"),
            "AddDir row hints must advertise add dir + Finder and omit adjust: {add_hints:?}"
        );

        // Enter on AddDir -> add `/tmp/cadence-sample-a`.
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        for ch in "/tmp/cadence-sample-a".chars() {
            app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
                .unwrap();
        }
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.config().sample_dirs,
            vec!["/tmp/cadence-sample-a".to_string()]
        );

        // Move down one row onto the newly added DirEntry.
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
            .unwrap();
        let dir_hints = app.commands().hints();
        assert!(
            dir_hints.iter().any(|(_, d)| d == "edit dir")
                && dir_hints.iter().any(|(_, d)| d == "remove dir")
                && !dir_hints.iter().any(|(_, d)| d == "adjust"),
            "DirEntry row hints must advertise edit dir + remove dir: {dir_hints:?}"
        );

        // Activating DirEntry opens inline directory edit pre-filled with the path (does not save config).
        let before_dirty = match app.frame_view(&snap, "").overlay {
            Some(crate::view::OverlayView::Settings(sv)) => sv.dirty,
            _ => panic!("expected Settings overlay"),
        };
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        let edit_hints = app.commands().hints();
        assert!(
            edit_hints.iter().any(|(_, d)| d == "save dir"),
            "Inline directory edit hints must advertise save dir: {edit_hints:?}"
        );
        let editing_view = match app.frame_view(&snap, "").overlay {
            Some(crate::view::OverlayView::Settings(sv)) => sv,
            _ => panic!("expected Settings overlay"),
        };
        assert_eq!(
            editing_view.dirty, before_dirty,
            "Activating DirEntry must not silently save config.json"
        );
        assert_eq!(
            editing_view
                .editing_prompt
                .as_ref()
                .map(|(_, text)| text.as_str()),
            Some("/tmp/cadence-sample-a"),
            "DirEntry activation must pre-fill inline directory editor"
        );

        // Clear and type a replacement directory path, then submit with Enter.
        app.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL))
            .unwrap();
        for ch in "/tmp/cadence-sample-b".chars() {
            app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
                .unwrap();
        }
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.config().sample_dirs,
            vec!["/tmp/cadence-sample-b".to_string()],
            "Submitting inline DirEntry edit must replace the directory in place"
        );
    }

    #[test]
    fn file_hub_export_render_row_ignores_e_and_hints_track_row() {
        let mut app = App::new_in_memory(Project::demo(), "export-hints.json".into()).unwrap();
        app.studio(crate::StudioCommand::file_tab(crate::FileHubTab::Save))
            .unwrap();

        // Save row 0 is SaveRow::Project — must omit `e edit path`.
        let save_proj_hints = app.commands().hints();
        assert!(
            !save_proj_hints.iter().any(|(_, d)| d == "edit path"),
            "SaveRow::Project must omit edit path hint: {save_proj_hints:?}"
        );
        // Move to SaveRow::ProjectAs — must advertise `e edit path`.
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
            .unwrap();
        let save_as_hints = app.commands().hints();
        assert!(
            save_as_hints.iter().any(|(_, d)| d == "edit path"),
            "SaveRow::ProjectAs must advertise edit path hint: {save_as_hints:?}"
        );

        // Switch to Export tab (`5`) and move down to ExportRow::RenderNow (row 4).
        app.key(KeyEvent::new(KeyCode::Char('5'), KeyModifiers::NONE))
            .unwrap();
        for _ in 0..4 {
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
                .unwrap();
        }
        let render_hints = app.commands().hints();
        assert!(
            !render_hints.iter().any(|(_, d)| d == "edit"),
            "ExportRow::RenderNow must omit edit hint: {render_hints:?}"
        );
        assert!(
            render_hints.iter().any(|(_, d)| d == "render"),
            "ExportRow::RenderNow must advertise render: {render_hints:?}"
        );

        // Pressing `e` on RenderNow must NOT enter export edit mode.
        app.key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE))
            .unwrap();
        assert!(
            !app.editor()
                .overlays()
                .file_hub()
                .expect("FileHub")
                .editing_export,
            "Pressing 'e' on ExportRow::RenderNow must not set editing_export"
        );

        // Move up to ExportRow::Scope and press `e` -> enters export edit mode with custom bars hint.
        for _ in 0..3 {
            app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))
                .unwrap();
        }
        app.key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE))
            .unwrap();
        let edit_hints = app.commands().hints();
        assert!(
            edit_hints.iter().any(|(_, d)| d == "bars"),
            "Export edit mode hints must advertise AdjustCustomBars ('bars'): {edit_hints:?}"
        );
    }

    #[test]
    fn jam_hud_projects_canonical_midi_notes_at_octave_extremes() {
        let mut app = App::new_in_memory(Project::demo(), "jam-oct.json".into()).unwrap();
        app.studio(crate::StudioCommand::EnterJam).unwrap();
        // Raise octave to maximum (octave 8).
        for _ in 0..8 {
            app.key(KeyEvent::new(KeyCode::Char('>'), KeyModifiers::NONE))
                .unwrap();
        }
        // Press `,` (highest Jam key, semitone 12) at octave 8 and verify held state & MIDI parity.
        app.key(KeyEvent::new(KeyCode::Char(','), KeyModifiers::NONE))
            .unwrap();
        let snap = AudioSnapshot::default();
        let hud = app.frame_view(&snap, "").jam_hud.expect("Jam HUD active");
        assert_eq!(hud.octave, 8);
        assert_eq!(hud.keys.len(), crate::input::NOTE_KEYS.len());
        for (semi, (projected, &ch)) in hud
            .keys
            .iter()
            .zip(crate::input::NOTE_KEYS.iter())
            .enumerate()
        {
            assert_eq!(projected.key, ch);
            assert_eq!(
                projected.midi,
                crate::input::midi_note(hud.octave, semi as i16),
                "JamHudView key '{ch}' must match canonical midi_note at octave 8"
            );
        }
        assert_eq!(hud.keys.last().unwrap().midi, 120);
        assert!(
            hud.keys.last().unwrap().held,
            "holding ',' at octave 8 must highlight the matching JamKeyView"
        );
    }

    #[test]
    fn every_overlay_view_projects_command_hints_from_one_source() {
        let mut app = App::new_in_memory(Project::demo(), "overlay-hints.json".into()).unwrap();
        let snap = AudioSnapshot::default();
        let lane_id = app.document().project().lanes[0].id;
        let rack_id = app.document().project().lanes[0].rack;
        // Add a Filter effect so Groove Browser has a real target device.
        app.studio(crate::StudioCommand::AddEffect {
            rack: cadence_core::mixer::RackRef::Rack(rack_id),
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        let filter_id = app
            .document()
            .project()
            .all_effects()
            .find(|fx| fx.kind.tag() == cadence_core::mixer::EffectKindTag::Filter)
            .expect("filter effect")
            .id;

        let check = |app: &mut App, label: &str| {
            let expected = app.commands().hints();
            assert!(
                !expected.is_empty(),
                "{label}: command hints must be non-empty"
            );
            let overlay = app
                .frame_view(&snap, "")
                .overlay
                .unwrap_or_else(|| panic!("{label}: expected overlay"));
            let projected = match &overlay {
                crate::view::OverlayView::Browser(v) => &v.hints,
                crate::view::OverlayView::PresetBrowser(v) => &v.hints,
                crate::view::OverlayView::GrooveBrowser(v) => &v.hints,
                crate::view::OverlayView::Settings(v) => &v.hints,
                crate::view::OverlayView::SongProperties(v) => &v.hints,
                crate::view::OverlayView::Picker(v) => &v.hints,
                crate::view::OverlayView::Help(v) => &v.hints,
                crate::view::OverlayView::Inspect { hints, .. } => hints,
                crate::view::OverlayView::Authoring(v) => &v.hints,
                crate::view::OverlayView::ValueInput(v) => &v.hints,
                crate::view::OverlayView::Palette(v) => &v.hints,
                crate::view::OverlayView::EventInspection(v) => &v.hints,
                crate::view::OverlayView::FileHub(v) => &v.hints,
                other => panic!("{label}: unexpected overlay {other:?}"),
            };
            assert_eq!(
                projected, &expected,
                "{label}: OverlayView.hints must mirror CommandView::hints()"
            );
        };

        // 1. Sample Browser
        app.studio(crate::StudioCommand::BrowseSamples).unwrap();
        check(&mut app, "Browser");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 2. Preset Browser
        app.studio(crate::StudioCommand::BrowsePresets(Some(rack_id)))
            .unwrap();
        check(&mut app, "PresetBrowser");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 3. Groove Browser
        app.studio(crate::StudioCommand::BrowseFilterGrooves(Some(filter_id)))
            .unwrap();
        check(&mut app, "GrooveBrowser");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 4. Settings
        app.studio(crate::StudioCommand::OpenSettings).unwrap();
        check(&mut app, "Settings");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 5. Song Properties
        app.studio(crate::StudioCommand::SONG_PROPERTIES).unwrap();
        check(&mut app, "SongProperties");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 6. Picker
        app.pointer_score(crate::pointer::ScoreOp::OpenLaneReplaceRack { lane_id })
            .unwrap();
        check(&mut app, "Picker");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 7. Help
        app.studio(crate::StudioCommand::HELP).unwrap();
        check(&mut app, "Help");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 8. Inspect
        app.studio(crate::StudioCommand::OpenInspect).unwrap();
        check(&mut app, "Inspect");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 9. Authoring
        app.studio(crate::StudioCommand::Workflow(crate::WorkflowKind::Place))
            .unwrap();
        check(&mut app, "Authoring");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 10. ValueInput
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput {
            address: cadence_core::params::ParamRef::Song {
                slot: cadence_core::params::ConductorSlotParam::Tempo,
            },
        })
        .unwrap();
        check(&mut app, "ValueInput");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 11. Palette
        app.studio(crate::StudioCommand::OpenPalette).unwrap();
        check(&mut app, "Palette");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 12. FileHub
        app.studio(crate::StudioCommand::file_tab(crate::FileHubTab::Export))
            .unwrap();
        check(&mut app, "FileHub");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // 13. EventInspection
        app.studio(crate::StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.view(crate::ViewOp::SetArrangeView {
            view: crate::ArrangeView::Overview,
        })
        .unwrap();
        let proj = app
            .document()
            .arrangement_projection(0, 64, Some(lane_id))
            .unwrap();
        let first_event = proj.notes.first().expect("demo arrangement note").key;
        app.view(crate::ViewOp::SelectArrangementEvent { event: first_event })
            .unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        check(&mut app, "EventInspection");
    }
}
