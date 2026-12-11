//! Fuzzy Action Palette (`` ` `` / `Cmd+K` / `:` -> `ActiveOverlay::Palette`).
use super::*;
use cadence_core::config::ThemeId;
use cadence_core::music::{key_prefers_flats, note_name_in_key, scale_label};

/// Semantic accent tone for an Action Palette category pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaletteCategoryTone {
    #[default]
    Focus,
    Routing,
    Modulation,
    Playhead,
    Edit,
}

impl PaletteCategoryTone {
    #[inline]
    pub fn for_category(category: &str) -> Self {
        match category {
            "SONG" | "AUTHOR" | "PATTERN" => Self::Routing,
            "SOUND" | "FX" | "RACK" => Self::Modulation,
            "TRANSPORT" | "SECTION" => Self::Playhead,
            "MIXER" | "EDIT" => Self::Edit,
            _ => Self::Focus,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PaletteItemView {
    pub category: &'static str,
    pub category_tone: PaletteCategoryTone,
    pub label: String,
    pub detail: String,
    pub shortcut: &'static str,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct PaletteView {
    pub query: String,
    pub items: Vec<PaletteItemView>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub total_matches: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct PaletteState {
    pub query: String,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
}

#[derive(Clone, Debug)]
enum PaletteAction {
    SongProperties {
        row: song_props::SongPropRow,
        edit: bool,
    },
    BrowsePresets,
    SavePreset,
    BrowseFilterGrooves,
    ForkFilterGroove,
    SaveFilterGroove,
    LoadFilterGrooveBank,
    RenameRack,
    DeleteRack,
    RenameEffect,
    RenameNode,
    RenameLane,
    ReloadSamples,
    ReloadPresets,
    BrowseSamples,
    SampleAutoSlice,
    SampleGridSlice,
    SampleSliceToKit,
    SampleWriteRiffMeta,
    SampleProcess(SampleEditOp),
    GoDeck(layout::DeckKind),
    GoDevices(DevicesTab),
    GoRack,
    AudioPanic,
    RestartAudio,
    RescanAudio,
    ToggleOutputMonitor,
    ToggleJam,
    ToggleStage,
    KeepFocusedOverride,
    KeepAllOverrides,
    KeepLiveValue {
        flatten: bool,
    },
    KeepAllLiveValues {
        flatten: bool,
    },
    ReleaseLiveValues,
    ReleaseFocusedLane,
    ReleaseAllLanes,
    LayoutPreset(u8),
    ToggleZoom,
    ZoomViewIn,
    ZoomViewOut,
    ZoomViewReset,
    PlayPause,
    Stop,
    CueBar,
    CancelAllPending,
    ToggleLoop,
    ToggleFollow,
    ToggleTakeArmed,
    DiscardTake,
    CycleEndRule,
    BounceSelection,
    ToggleAudioRecord,
    OpenRecordDialog,
    CycleInputMonitor,
    CreateNode,
    DeriveNode,
    VaryNode,
    DetachNode,
    ForkNode,
    FreezeNode,
    DeleteNode,
    ToggleTransformBypass,
    AddControlTransform,
    AddVelocityTransform,
    SetSectionConductor(Option<Id>, ConductorSlotParam),
    SetSongTimeSignature,
    SetSectionTimeSignature(Id),
    SetNoteSubStepOffset,
    PinSectionValue(Id),
    PinInstanceValue(Id),
    SetPlacementContext(Id),
    OpenInspect,
    NewProject,
    Workflow(WorkflowKind),
    QuickAddEffect(&'static str),
    ClearMeters,
    OpenFileHub(FileHubTab),
    SaveMidiProfileHub,
    LoadMidiProfileHub,
    OpenSettings,
    OpenSettingsRow(SettingsCoreRow),
    ToggleKeyHints,
    ToggleTopBarCpu,
    CycleTopBarMeter,
    ToggleArrangeLaneMeters,
    SetTheme(ThemeId),
    OpenHelp,
    OpenAssets,
    Quit,
    Undo,
    Redo,
    JumpSection(Id),
    LoopSection(Id),
    /// Place another instance of the section at the Arrange cursor's bar.
    PlaceSection(Id),
    /// Remove the placed instance of the section at the Arrange cursor.
    UnplaceSection(Id),
    /// Make the section what is heard at the Arrange cursor: under one of its instances,
    /// take in what the song plays there; elsewhere, redefine it from those bars.
    CaptureSection(Id),
    /// Write the instance under the Arrange cursor back to the song.
    DetachSection(Id),
    /// Make the section's block under the Arrange cursor this instance's own.
    OwnSectionBlock,
    /// Revert an instance-owned override block back to the section's shared block.
    RevertSectionBlock(Id),
    SilenceLaneAtCursor,
    ToggleFoldSharedLanes,
    WrapTransform,
    ExtractRhythm,
    ExtractContour,
    OpenSection(Id),
    OpenNode(Id),
    OpenRack(RackRef),
    OpenEffect(Id),
    OpenLane(Id),
    InspectLane(Id),
    OpenModulation(Id),
    ReplacePlacement(Id, verbs::Replace),
}

impl PaletteAction {
    const fn from_static_op(op: crate::commands::StaticPaletteOp) -> Self {
        use crate::commands::StaticPaletteOp as Op;
        match op {
            Op::ReloadPresets => Self::ReloadPresets,
            Op::ReloadSamples => Self::ReloadSamples,
            Op::BrowseSamples => Self::BrowseSamples,
            Op::SampleAutoSlice => Self::SampleAutoSlice,
            Op::SampleGridSlice => Self::SampleGridSlice,
            Op::SampleSliceToKit => Self::SampleSliceToKit,
            Op::SampleWriteRiffMeta => Self::SampleWriteRiffMeta,
            Op::SampleProcess(edit) => Self::SampleProcess(edit),
            Op::Workflow(kind) => Self::Workflow(kind),
            Op::Stop => Self::Stop,
            Op::DiscardTake => Self::DiscardTake,
            Op::ToggleLoop => Self::ToggleLoop,
            Op::ToggleFollow => Self::ToggleFollow,
            Op::BounceSelection => Self::BounceSelection,
            Op::ToggleAudioRecord => Self::ToggleAudioRecord,
            Op::OpenRecordDialog => Self::OpenRecordDialog,
            Op::CycleInputMonitor => Self::CycleInputMonitor,
            Op::CreateNode => Self::CreateNode,
            Op::DeriveNode => Self::DeriveNode,
            Op::WrapTransform => Self::WrapTransform,
            Op::AddControlTransform => Self::AddControlTransform,
            Op::AddVelocityTransform => Self::AddVelocityTransform,
            Op::ToggleTransformBypass => Self::ToggleTransformBypass,
            Op::VaryNode => Self::VaryNode,
            Op::DetachNode => Self::DetachNode,
            Op::RenameNode => Self::RenameNode,
            Op::RenameLane => Self::RenameLane,
            Op::RenameEffect => Self::RenameEffect,
            Op::ForkFilterGroove => Self::ForkFilterGroove,
            Op::SaveFilterGroove => Self::SaveFilterGroove,
            Op::LoadFilterGrooveBank => Self::LoadFilterGrooveBank,
            Op::ClearMeters => Self::ClearMeters,
            Op::GoDeck(kind) => Self::GoDeck(kind),
            Op::GoDevices(tab) => Self::GoDevices(tab),
            Op::AudioPanic => Self::AudioPanic,
            Op::RestartAudio => Self::RestartAudio,
            Op::RescanAudio => Self::RescanAudio,
            Op::ToggleOutputMonitor => Self::ToggleOutputMonitor,
            Op::LayoutPreset(p) => Self::LayoutPreset(p),
            Op::ToggleZoom => Self::ToggleZoom,
            Op::ZoomViewIn => Self::ZoomViewIn,
            Op::ZoomViewOut => Self::ZoomViewOut,
            Op::ZoomViewReset => Self::ZoomViewReset,
            Op::NewProject => Self::NewProject,
            Op::OpenFileHub(tab) => Self::OpenFileHub(tab),
            Op::SaveMidiProfileHub => Self::SaveMidiProfileHub,
            Op::LoadMidiProfileHub => Self::LoadMidiProfileHub,
            Op::CueBar => Self::CueBar,
            Op::KeepFocusedOverride => Self::KeepFocusedOverride,
            Op::KeepAllOverrides => Self::KeepAllOverrides,
            Op::ReleaseFocusedLane => Self::ReleaseFocusedLane,
            Op::ReleaseAllLanes => Self::ReleaseAllLanes,
            Op::CancelAllPending => Self::CancelAllPending,
            Op::ForkNode => Self::ForkNode,
            Op::FreezeNode => Self::FreezeNode,
            Op::DeleteNode => Self::DeleteNode,
            Op::OpenInspect => Self::OpenInspect,
            Op::OpenSettings => Self::OpenSettings,
            Op::SetTheme(theme) => Self::SetTheme(theme),
            Op::OpenHelp => Self::OpenHelp,
            Op::OpenAssets => Self::OpenAssets,
            Op::Quit => Self::Quit,
            Op::Undo => Self::Undo,
            Op::Redo => Self::Redo,
        }
    }
}

#[derive(Clone, Debug)]
struct PaletteEntry {
    category: &'static str,
    label: String,
    detail: String,
    keywords: String,
    shortcut: &'static str,
    priority: i32,
    action: PaletteAction,
}

/// Crisp subsequence fuzzy scorer (higher is better; `None` means no match).
/// Matches every whitespace-separated token in `query` against `haystack`, rewarding
/// exact prefix matches, word-boundary hits, and consecutive character runs.
fn fuzzy_score(query: &str, label: &str, extra: &str) -> Option<i32> {
    let q = query.trim();
    if q.is_empty() {
        return Some(0);
    }
    let label_lc = label.to_ascii_lowercase();
    let full_lc = format!("{label_lc} {}", extra.to_ascii_lowercase());
    let mut total = 0i32;

    for token in q.split_whitespace() {
        let tok = token.to_ascii_lowercase();
        if tok.is_empty() {
            continue;
        }
        if let Some(label_score) = score_token(&tok, &label_lc) {
            total += label_score + 40;
        } else {
            total += score_token(&tok, &full_lc)?;
        }
    }
    Some(total)
}

fn score_token(needle: &str, haystack: &str) -> Option<i32> {
    if haystack == needle {
        return Some(240);
    }
    if haystack.starts_with(needle) {
        return Some(190);
    }
    if let Some(pos) = haystack.find(needle) {
        let at_word_start = pos == 0
            || haystack[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_ascii_alphanumeric());
        return Some(if at_word_start { 150 } else { 110 } - (pos as i32).min(40));
    }
    // Subsequence match with word-boundary & adjacency bonuses.
    let hay_chars: Vec<char> = haystack.chars().collect();
    let mut h_idx = 0usize;
    let mut last_match: Option<usize> = None;
    let mut score = 40i32;
    for nc in needle.chars() {
        let mut found = None;
        for (i, &hc) in hay_chars.iter().enumerate().skip(h_idx) {
            if hc == nc {
                found = Some(i);
                break;
            }
        }
        let pos = found?;
        if last_match.is_some_and(|prev| prev + 1 == pos) {
            score += 14;
        }
        if pos == 0 || !hay_chars[pos - 1].is_ascii_alphanumeric() {
            score += 12;
        }
        score -= (pos.saturating_sub(h_idx) as i32).min(8);
        last_match = Some(pos);
        h_idx = pos + 1;
    }
    Some(score)
}

impl App {
    /// Open the Fuzzy Action Palette (`` ` `` or `Cmd/Ctrl+K`), optionally pre-populated with `initial`.
    pub(crate) fn open_palette(&mut self, initial: String) {
        self.input.count = None;
        self.overlays.open_palette(Box::new(PaletteState {
            query: initial,
            cursor: 0,
            scroll_offset: None,
        }));
    }

    fn focused_live_value_target(&self) -> Option<ParamAddress> {
        if let Some(ControlTarget::Param(addr)) = self.selected_control().map(|c| c.target) {
            if self.live.live_value(addr).is_some() {
                return Some(addr);
            }
        }
        if let Some(addr) = self.focused_param_address() {
            if self.live.live_value(addr).is_some() {
                return Some(addr);
            }
        }
        self.live.live_values().last().map(|(addr, _)| *addr)
    }

    fn build_palette_entries(&self) -> Vec<PaletteEntry> {
        let p = self.doc.project();
        let mut entries: Vec<PaletteEntry> =
            Vec::with_capacity(96 + p.sections.len() + p.nodes.len() + p.racks.len());

        fn push(
            entries: &mut Vec<PaletteEntry>,
            category: &'static str,
            label: impl Into<String>,
            detail: impl Into<String>,
            keywords: impl Into<String>,
            shortcut: &'static str,
            action: PaletteAction,
        ) {
            entries.push(PaletteEntry {
                category,
                label: label.into(),
                detail: detail.into(),
                keywords: keywords.into(),
                shortcut,
                priority: 0,
                action,
            });
        }

        // 1. Song / Project Properties
        let song_root = note_name_in_key(p.root_midi, key_prefers_flats(p.root_midi, &p.scale));
        push(
            &mut entries,
            "SONG",
            "Song Properties",
            format!(
                "{} · {:.0} BPM · {} {} · {} bars",
                p.title,
                p.bpm,
                song_root,
                scale_label(&p.scale),
                p.bars
            ),
            "project properties tempo bpm key scale bars end rule timing",
            "Cmd/Ctrl+I · G → F → R",
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::Title,
                edit: false,
            },
        );
        push(
            &mut entries,
            "SONG",
            "Set Song Key & Scale",
            format!("Currently {} {}", song_root, scale_label(&p.scale)),
            "song key scale root major minor dorian phrygian lydian mixolydian blues chromatic",
            "Cmd/Ctrl+I",
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::KeyRoot,
                edit: false,
            },
        );
        push(
            &mut entries,
            "SONG",
            "Set Tempo (BPM)",
            format!("Currently {:.1} BPM", p.bpm),
            "song tempo bpm speed",
            "Cmd/Ctrl+I",
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::Tempo,
                edit: false,
            },
        );
        push(
            &mut entries,
            "SONG",
            "Set Song Length (Bars)",
            format!("Currently {} bars", p.bars),
            "song length bars arrangement duration",
            "Cmd/Ctrl+I",
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::Bars,
                edit: false,
            },
        );
        push(
            &mut entries,
            "SONG",
            "Rename Song",
            format!("Currently '{}'", p.title),
            "song title rename project",
            "Cmd/Ctrl+I",
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::Title,
                edit: true,
            },
        );

        // 2. Sound / Racks / Presets
        let active_voice_label = self
            .active_voice_rack_id()
            .and_then(|id| self.rack(id))
            .map(|r| {
                let voice = r.voice.as_ref();
                let zones = voice.map_or(0, |v| v.zones.len());
                let mods: usize =
                    voice.map_or(0, |v| v.zones.iter().map(|z| z.modules.len()).sum());
                format!("{} (Rack · {zones}z/{mods}m)", r.name)
            })
            .unwrap_or_else(|| "Active Voice Rack".into());
        let active_rack_label = self.rack_name(self.selected_rack()).to_string();
        push(
            &mut entries,
            "SOUND",
            "Browse Rack Presets",
            format!("Live non-destructive preview on {active_voice_label}"),
            "preset browser presets patch sound instrument load",
            "3: Q → Presets",
            PaletteAction::BrowsePresets,
        );
        if let Some(last) = entries.last_mut() {
            last.priority = 12;
        }
        push(
            &mut entries,
            "SOUND",
            "Save Rack Preset",
            format!("Save {active_voice_label} to disk"),
            "save preset export patch instrument json",
            "Cmd/Ctrl+Shift+S",
            PaletteAction::SavePreset,
        );
        push(
            &mut entries,
            "SOUND",
            "Rename Sound Rack",
            format!("Rename {active_rack_label}"),
            "rename rack instrument channel sound bus strip",
            "R",
            PaletteAction::RenameRack,
        );
        push(
            &mut entries,
            "SOUND",
            "Delete Sound Rack",
            format!("Delete {active_rack_label} (with dependency confirmation)"),
            "delete remove rack instrument channel bus sound",
            "3: Shift+X",
            PaletteAction::DeleteRack,
        );
        // Static commands from the authoritative declarative `COMMANDS` registry
        for spec in crate::commands::COMMANDS {
            entries.push(PaletteEntry {
                category: spec.category,
                label: spec.label.to_owned(),
                detail: spec.detail.to_owned(),
                keywords: format!("{} {}", spec.id, spec.keywords),
                shortcut: spec.shortcut,
                priority: spec.priority,
                action: PaletteAction::from_static_op(spec.op),
            });
        }

        // 3. Transport & Takes
        push(
            &mut entries,
            "TRANSPORT",
            if self.live.playing {
                "Pause Playback"
            } else {
                "Play Song"
            },
            "Toggle song playback",
            "play pause transport start",
            "Space",
            PaletteAction::PlayPause,
        );
        push(
            &mut entries,
            "TRANSPORT",
            if self.takes.armed {
                "Disarm Take Recording"
            } else {
                "Arm Take Recording"
            },
            "Toggle take recording on playback",
            "arm take disarm record performance",
            "T → R → T",
            PaletteAction::ToggleTakeArmed,
        );
        push(
            &mut entries,
            "TRANSPORT",
            "Cycle Song End Rule",
            format!("Currently {:?}", p.end),
            "end rule loop stop continue",
            "T → D",
            PaletteAction::CycleEndRule,
        );

        // 4. Authoring & Mixing Workflows
        if let Some(pid) = match self.detail {
            Detail::Placement(id) => Some(id),
            _ => self.selected_placement,
        } {
            push(
                &mut entries,
                "AUTHOR",
                "Replace Placement Node",
                "Swap the node played by the focused placement",
                "replace placement node pattern swap",
                "R",
                PaletteAction::ReplacePlacement(pid, verbs::Replace::Node),
            );
            push(
                &mut entries,
                "AUTHOR",
                "Replace Placement Sound Rack",
                "Swap the Voice Rack played by the focused placement's lane",
                "replace placement rack instrument sound swap",
                "R (on Rack)",
                PaletteAction::ReplacePlacement(pid, verbs::Replace::Rack),
            );
            let ctx_desc = self
                .placement(pid)
                .map(|(_, pl)| format!("Currently {}", self.format_context_mode(pl.context)))
                .unwrap_or_else(|| "Follow / Own / Instance".into());
            push(
                &mut entries,
                "ARRANGE",
                "Set Placement Context",
                format!("{ctx_desc} · Follow, Own, or specific section instance"),
                "placement context follow own instance harmony key tempo feel",
                "Click / E",
                PaletteAction::SetPlacementContext(pid),
            );
        }
        let extract_target_name = self
            .active_node_for_extract()
            .and_then(|id| self.node(id))
            .map(Node::display_name);
        push(
            &mut entries,
            "AUTHOR",
            "Extract Rhythm from Node",
            extract_target_name.as_deref().map_or_else(
                || "Extract a literal Rhythm node from the active Notes node".into(),
                |name| format!("Extract literal Rhythm hits from '{name}'"),
            ),
            "extract rhythm hits trigger node pattern notes derive separate",
            "Palette",
            PaletteAction::ExtractRhythm,
        );
        push(
            &mut entries,
            "AUTHOR",
            "Extract Contour from Node",
            extract_target_name.as_deref().map_or_else(
                || "Extract a literal Degrees Values contour from the active Notes node".into(),
                |name| format!("Extract literal Degrees Values contour from '{name}'"),
            ),
            "extract contour degrees values melody pitch node pattern notes derive separate",
            "Palette",
            PaletteAction::ExtractContour,
        );
        let bar_map = p.bar_map();
        let silence_detail = self.selected_lane.and_then(|id| self.lane(id)).map_or_else(
            || "Silence the focused Arrange lane over the highlighted block or section".into(),
            |lane| {
                format!(
                    "Toggle silence on '{}' at bar {}",
                    lane.name,
                    bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar + 1
                )
            },
        );
        push(
            &mut entries,
            "ARRANGE",
            "Silence Lane at Cursor",
            silence_detail,
            "silence lane mute gap block rest section override arrange",
            "Palette",
            PaletteAction::SilenceLaneAtCursor,
        );
        let fold_detail = self
            .selected_lane
            .and_then(|id| self.lane(id))
            .and_then(|lane| {
                self.lane_racks(lane).into_iter().find_map(|rack_id| {
                    let count = self.shared_rack_lanes(rack_id).len();
                    (count >= 2).then(|| {
                        let rack_name = self.rack(rack_id).map_or("Rack", |r| r.name.as_str());
                        if self.arrange_ui.folded_racks.contains(&rack_id) {
                            format!("Unfold {rack_name} ({count} shared lanes)")
                        } else {
                            format!("Fold {count} lanes sharing {rack_name} into one row")
                        }
                    })
                })
            })
            .unwrap_or_else(|| {
                "Collapse or expand Arrange lanes sharing the same Sound Rack".into()
            });
        push(
            &mut entries,
            "ARRANGE",
            "Fold / Unfold Shared Rack Lanes",
            fold_detail,
            "fold unfold collapse expand shared rack instrument lanes arrange group",
            "1: Q → F → F",
            PaletteAction::ToggleFoldSharedLanes,
        );
        push(
            &mut entries,
            "SECTION",
            "Set Section Tempo",
            self.section_at_cursor().map_or_else(
                || "Choose a section and override its tempo (BPM)".into(),
                |placed| format!("Override tempo (BPM) on section '{}'", placed.name),
            ),
            "set section tempo bpm conductor speed override",
            "Palette",
            PaletteAction::SetSectionConductor(
                self.section_at_cursor().map(|p| p.section),
                ConductorSlotParam::Tempo,
            ),
        );
        push(
            &mut entries,
            "SECTION",
            "Set Section Feel",
            self.section_at_cursor().map_or_else(
                || "Choose a section and override its swing/feel amount".into(),
                |placed| format!("Override feel/swing on section '{}'", placed.name),
            ),
            "set section feel swing groove conductor override",
            "Palette",
            PaletteAction::SetSectionConductor(
                self.section_at_cursor().map(|p| p.section),
                ConductorSlotParam::Feel,
            ),
        );
        push(
            &mut entries,
            "MIXER",
            "Add Effect (Choose Kind)",
            format!("Add chain FX onto {}", self.rack_name(self.selected_rack())),
            "add effect fx insert chain plugin",
            "4: C",
            PaletteAction::Workflow(WorkflowKind::Effect),
        );
        for (fx_kind, fx_label, fx_detail) in [
            (
                "reverb",
                "Add Effect: Reverb",
                "Lush algorithmic stereo reverb",
            ),
            (
                "delay",
                "Add Effect: Delay",
                "Tempo-synced ping-pong stereo delay",
            ),
            (
                "filter",
                "Add Effect: Filter",
                "Resonant SVF filter with rhythmic envelope",
            ),
            ("eq", "Add Effect: EQ", "3-band parametric equalizer"),
            (
                "compressor",
                "Add Effect: Compressor",
                "Dynamics bus compressor with gain reduction",
            ),
            (
                "distortion",
                "Add Effect: Distortion",
                "Waveshaper drive & tone saturation",
            ),
            (
                "chorus",
                "Add Effect: Chorus",
                "Modulated stereo chorus widener",
            ),
            (
                "limiter",
                "Add Effect: Limiter",
                "Lookahead brickwall peak limiter",
            ),
        ] {
            push(
                &mut entries,
                "FX",
                fx_label,
                format!(
                    "Add on {} · {fx_detail}",
                    self.rack_name(self.selected_rack())
                ),
                format!("fx effect insert chain {fx_kind} {fx_detail}"),
                "4: C",
                PaletteAction::QuickAddEffect(fx_kind),
            );
        }
        push(
            &mut entries,
            "FX",
            "Browse Filter Grooves",
            format!(
                "Live non-destructive Filter groove picker ({} grooves loaded)",
                self.assets.filter_grooves.len()
            ),
            "filter groove browser picker pcf rhythmic envelope pattern",
            "FX: E / Q",
            PaletteAction::BrowseFilterGrooves,
        );
        push(
            &mut entries,
            "DECK",
            "Open Sound Rack",
            format!("Inspect {active_rack_label}"),
            "deck sound rack instrument synth sampler kit modular bus return master",
            "3",
            PaletteAction::GoRack,
        );
        push(
            &mut entries,
            "LIVE",
            if self.is_jam() {
                "Leave Jam Mode"
            } else {
                "Toggle Jam Mode"
            },
            "Open or close the floating live performance keyboard & launch surface",
            "toggle jam live keyboard perform surface",
            "Cmd/Ctrl+J",
            PaletteAction::ToggleJam,
        );
        push(
            &mut entries,
            "LIVE",
            if self.staging.is_some() {
                "Fire / Finish Staged Changes"
            } else {
                "Stage Live Changes"
            },
            "Start synchronized multi-lane staging or open Stage finish prompt",
            "stage staging fire synchronized live launch",
            "Alt+Enter",
            PaletteAction::ToggleStage,
        );
        let live_val_count = self.live.live_values().len();
        let focused_live_desc = self.focused_live_value_target().map_or_else(
            || "Commit active live value as a curve breakpoint (or constant if undriven)".into(),
            |addr| {
                format!(
                    "Commit live value on {} (breakpoint default)",
                    self.param_label(addr)
                )
            },
        );
        push(
            &mut entries,
            "LIVE",
            "Keep Live Value",
            focused_live_desc,
            "keep live value commit breakpoint ride automation parameter",
            "Palette",
            PaletteAction::KeepLiveValue { flatten: false },
        );
        push(
            &mut entries,
            "LIVE",
            "Flatten Live Value to Constant",
            self.focused_live_value_target().map_or_else(
                || "Write active live value directly as a constant parameter value".into(),
                |addr| {
                    format!(
                        "Flatten live value on {} to constant",
                        self.param_label(addr)
                    )
                },
            ),
            "flatten live value constant keep commit ride overwrite",
            "Palette",
            PaletteAction::KeepLiveValue { flatten: true },
        );
        push(
            &mut entries,
            "LIVE",
            "Keep All Live Values",
            if live_val_count > 0 {
                format!(
                    "Commit all {live_val_count} active live value{} (breakpoint default)",
                    if live_val_count == 1 { "" } else { "s" }
                )
            } else {
                "Commit all active live values into the document (breakpoint default)".into()
            },
            "keep all live values commit breakpoints ride automation",
            "Palette",
            PaletteAction::KeepAllLiveValues { flatten: false },
        );
        push(
            &mut entries,
            "LIVE",
            "Flatten All Live Values to Constant",
            if live_val_count > 0 {
                format!(
                    "Flatten all {live_val_count} active live value{} directly to constants",
                    if live_val_count == 1 { "" } else { "s" }
                )
            } else {
                "Flatten all active live values directly to constant parameter values".into()
            },
            "flatten all live values constant keep commit overwrite",
            "Palette",
            PaletteAction::KeepAllLiveValues { flatten: true },
        );
        push(
            &mut entries,
            "LIVE",
            "Release All Live Values",
            if live_val_count > 0 {
                format!(
                    "Release {live_val_count} active live value{} back to authored state",
                    if live_val_count == 1 { "" } else { "s" }
                )
            } else {
                "Release all live parameter rides back to authored values".into()
            },
            "release clear all live values ride reset",
            "Palette",
            PaletteAction::ReleaseLiveValues,
        );
        push(
            &mut entries,
            "APP",
            "Toggle Contextual Key Hints",
            if self.view_state.tips {
                "Currently visible · hide contextual footer shortcut hints"
            } else {
                "Currently hidden · show contextual footer shortcut hints"
            },
            "toggle contextual key hints tips footer bar",
            "Cmd/Ctrl+,",
            PaletteAction::ToggleKeyHints,
        );
        push(
            &mut entries,
            "VIEW",
            "Toggle Top-Bar DSP CPU Pill",
            if self.config.show_top_bar_cpu {
                "Currently visible · hide DSP CPU pill in the top bar"
            } else {
                "Currently hidden · show DSP CPU pill in the top bar"
            },
            "toggle top bar dsp cpu load meter chrome monitoring",
            "Cmd/Ctrl+,",
            PaletteAction::ToggleTopBarCpu,
        );
        push(
            &mut entries,
            "VIEW",
            "Cycle Top-Bar Stereo Meter",
            format!(
                "Currently {} · cycle Auto (Output hidden) / Always / Off",
                self.config.top_bar_meter.label()
            ),
            "cycle top bar stereo meter compact final chrome output hidden",
            "Cmd/Ctrl+,",
            PaletteAction::CycleTopBarMeter,
        );
        push(
            &mut entries,
            "VIEW",
            "Toggle Arrange Lane Meters",
            if self.config.show_arrange_lane_meters {
                "Currently visible · hide vertical per-lane meter pills in Arrange"
            } else {
                "Currently hidden · show vertical per-lane meter pills in Arrange"
            },
            "toggle arrange lane meters vertical gutter level monitoring",
            "Cmd/Ctrl+,",
            PaletteAction::ToggleArrangeLaneMeters,
        );
        let default_scale_lbl = cadence_core::music::named_scale(&self.config.default_scale)
            .map(|s| scale_label(&s))
            .unwrap_or("Natural Minor");
        push(
            &mut entries,
            "APP",
            "Default New-Project Scale",
            format!("Currently {default_scale_lbl} · edit in Settings"),
            "default scale new project settings key",
            "Cmd/Ctrl+,",
            PaletteAction::OpenSettingsRow(SettingsCoreRow::DefaultScale),
        );
        if self.can_edit_current_node_notes() {
            push(
                &mut entries,
                "AUTHOR",
                "Set Note Sub-Step Offset",
                format!(
                    "Set exact micro-timing offset on step {} (e.g. 1/3, 1/2, 2/3, 3/4, 0.15)",
                    self.cursor + 1
                ),
                "substep offset micro timing flam triplet swing nudge fraction pattern note",
                "2: Q",
                PaletteAction::SetNoteSubStepOffset,
            );
        }
        push(
            &mut entries,
            "SONG",
            "Set Song Time Signature",
            format!(
                "Currently {} ({} steps/bar) · e.g. 4/4, 3/4, 6/8, 7/8, 5/4",
                p.time_signature.label(),
                p.time_signature.steps_per_bar()
            ),
            "time signature meter bars beats compound 3/4 4/4 5/4 6/8 7/8 9/8 12/8",
            "Cmd/Ctrl+I",
            PaletteAction::SetSongTimeSignature,
        );

        // 7. Dynamic Live Project Entries (Sections, Nodes, Instruments, Channels, Effects, Lanes, Modulations)
        for sec in &p.sections {
            let sec_meter = sec.conductor.time_signature.unwrap_or(p.time_signature);
            let len_bars = sec
                .length_steps
                .div_ceil(sec_meter.steps_per_bar() as u32)
                .max(1);
            let placed = match p.instances_of(sec.id).as_slice() {
                [] => "not placed".to_string(),
                [only] => format!(
                    "bar {}",
                    bar_map.bar_at_step(u64::from(only.start_step)).bar + 1
                ),
                several => format!(
                    "placed {} times from bar {}",
                    several.len(),
                    bar_map.bar_at_step(u64::from(several[0].start_step)).bar + 1
                ),
            };
            push(
                &mut entries,
                "SECTION",
                format!("Open Section: ~{}", sec.name),
                format!("Open Conductor Orbit & section inspector · {len_bars} bars · {placed}"),
                format!(
                    "open section inspect detail orbit ~{} {}",
                    sec.name, sec.name
                ),
                "Section",
                PaletteAction::OpenSection(sec.id),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Jump Section: {}", sec.name),
                format!("{len_bars} bars · {placed}"),
                format!("jump section goto {}", sec.name),
                "Alt+1–0",
                PaletteAction::JumpSection(sec.id),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Loop Section: {}", sec.name),
                format!("Loop its next {len_bars} bars · {placed}"),
                format!("loop section repeat {}", sec.name),
                "T → E",
                PaletteAction::LoopSection(sec.id),
            );
            // What can be done with the section at the Arrange cursor's bar.
            let here = bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar + 1;
            let placed_here = self
                .section_at_cursor()
                .filter(|placed| placed.section == sec.id);
            if let Some(placed_here) = placed_here {
                let placed_bar = bar_map.bar_at_step(u64::from(placed_here.start_step)).bar + 1;
                push(
                    &mut entries,
                    "SECTION",
                    format!("Capture Into Section: {}", sec.name),
                    "Take what the song plays under it here; every instance plays it",
                    format!("capture section own take {}", sec.name),
                    "Palette",
                    PaletteAction::CaptureSection(sec.id),
                );
                if self.section_block_at_cursor().is_some() {
                    push(
                        &mut entries,
                        "SECTION",
                        format!("Make This Block This {}'s Own", sec.name),
                        "Edits then stay on this instance only; Scope or x reverts to every instance",
                        format!("own vary override instance block {}", sec.name),
                        "Palette",
                        PaletteAction::OwnSectionBlock,
                    );
                }
                if let Some((block, _)) = self.instance_block_at_cursor() {
                    push(
                        &mut entries,
                        "SECTION",
                        format!("Revert This Block To Every {}", sec.name),
                        "Remove this instance's override so the section's shared block plays again",
                        format!("revert shared section block override {}", sec.name),
                        "Palette",
                        PaletteAction::RevertSectionBlock(block.id()),
                    );
                }
                push(
                    &mut entries,
                    "SECTION",
                    format!("Pin Parameter on Instance: {} @ bar {placed_bar}", sec.name),
                    "Pin any sound or score parameter override for this section instance only",
                    format!("pin value parameter override instance section {}", sec.name),
                    "",
                    PaletteAction::PinInstanceValue(placed_here.instance),
                );
                push(
                    &mut entries,
                    "SECTION",
                    format!("Detach Section Here: {}", sec.name),
                    "These bars become the song's own placements again",
                    format!("detach section unfold edit {}", sec.name),
                    "Palette",
                    PaletteAction::DetachSection(sec.id),
                );
                push(
                    &mut entries,
                    "SECTION",
                    format!("Unplace Section Here: {}", sec.name),
                    format!(
                        "Remove this instance of {} from bar {placed_bar} (keeps the section definition)",
                        sec.name
                    ),
                    format!("unplace remove instance section {}", sec.name),
                    "",
                    PaletteAction::UnplaceSection(placed_here.instance),
                );
            } else {
                push(
                    &mut entries,
                    "SECTION",
                    format!("Place Section Here: {}", sec.name),
                    format!("Another instance at bar {here} · {placed}"),
                    format!("place section instance repeat {}", sec.name),
                    "",
                    PaletteAction::PlaceSection(sec.id),
                );
                push(
                    &mut entries,
                    "SECTION",
                    format!("Redefine Section From Here: {}", sec.name),
                    format!("It becomes what bar {here} onward plays, and is placed here"),
                    format!("capture redefine section from {}", sec.name),
                    "",
                    PaletteAction::CaptureSection(sec.id),
                );
            }
            push(
                &mut entries,
                "SECTION",
                format!("Pin Parameter on Section: {}", sec.name),
                "Pin any sound or score parameter value across every instance of this section",
                format!("pin value parameter section conductor {}", sec.name),
                "",
                PaletteAction::PinSectionValue(sec.id),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Set Section Tempo: {}", sec.name),
                sec.conductor.tempo.map_or_else(
                    || format!("Currently inherited ({:.1} BPM)", p.bpm),
                    |t| format!("Currently {t:.1} BPM"),
                ),
                format!("set section tempo bpm {}", sec.name),
                "",
                PaletteAction::SetSectionConductor(Some(sec.id), ConductorSlotParam::Tempo),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Set Section Feel: {}", sec.name),
                sec.conductor.feel.map_or_else(
                    || "Currently inherited (song)".into(),
                    |f| format!("Currently {:.0}%", f * 100.0),
                ),
                format!("set section feel swing {}", sec.name),
                "",
                PaletteAction::SetSectionConductor(Some(sec.id), ConductorSlotParam::Feel),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Set Section Time Signature: {}", sec.name),
                sec.conductor.time_signature.map_or_else(
                    || format!("Currently inherited ({})", p.time_signature.label()),
                    |ts| {
                        format!(
                            "Currently {} ({} steps/bar)",
                            ts.label(),
                            ts.steps_per_bar()
                        )
                    },
                ),
                format!("set section meter time signature {}", sec.name),
                "",
                PaletteAction::SetSectionTimeSignature(sec.id),
            );
        }
        let node_counts = p.pointer_counts();
        for node in p
            .nodes
            .iter()
            .filter(|n| n.is_named() || node_counts.get(&n.id).copied().unwrap_or(0) >= 2)
        {
            let name = node.display_name();
            let lbl = node.body.label();
            push(
                &mut entries,
                "PATTERN",
                format!("Open Pattern: {name}"),
                format!("{} · {}", lbl, node.body.summary()),
                format!("open pattern node material {name} {lbl}"),
                "2",
                PaletteAction::OpenNode(node.id),
            );
        }
        for r_ref in self.all_racks() {
            let rack_name = self.rack_name(r_ref).to_string();
            let detail = match r_ref {
                RackRef::Master => format!("Master Rack · {} FX", p.master.chain.len()),
                RackRef::Rack(rid) => self.rack(rid).map_or_else(
                    || "Rack".into(),
                    |r| match r.voice.as_ref() {
                        Some(voice) => {
                            let zones = voice.zones.len();
                            let mods: usize = voice.zones.iter().map(|z| z.modules.len()).sum();
                            format!(
                                "Voice · {zones}z/{mods}m → {} · {} FX",
                                self.rack_name(r.out.output),
                                r.chain.len()
                            )
                        }
                        None => format!(
                            "{} → {} · {} FX",
                            r.role.label(),
                            self.rack_name(r.out.output),
                            r.chain.len()
                        ),
                    },
                ),
            };
            push(
                &mut entries,
                "RACK",
                format!("Open Rack: {rack_name}"),
                detail,
                format!("open rack sound instrument channel bus return strip {rack_name}"),
                "3",
                PaletteAction::OpenRack(r_ref),
            );
        }
        for (owner, dev) in p.all_effects_with_owner() {
            let rack_name = self.rack_name(owner);
            let state = if dev.bypassed { " · bypassed" } else { "" };
            push(
                &mut entries,
                "EFFECT",
                format!("Open Effect: {}", dev.name),
                format!("{} on {rack_name}{state}", dev.kind.label()),
                format!(
                    "open effect fx insert chain {} {} {rack_name}",
                    dev.name,
                    dev.kind.label()
                ),
                "FX",
                PaletteAction::OpenEffect(dev.id),
            );
        }
        for lane in &p.lanes {
            let rack_name = self.rack(lane.rack).map_or("?", |r| r.name.as_str());
            push(
                &mut entries,
                "LANE",
                format!("Open Lane: {}", lane.name),
                format!(
                    "{rack_name} · {} placement{} · {} launch slot{}",
                    p.placements_on(lane),
                    if p.placements_on(lane) == 1 { "" } else { "s" },
                    lane.launch.len(),
                    if lane.launch.len() == 1 { "" } else { "s" }
                ),
                format!("open lane track arrange {} {rack_name}", lane.name),
                "1",
                PaletteAction::OpenLane(lane.id),
            );
            push(
                &mut entries,
                "LANE",
                format!("Inspect Lane: {}", lane.name),
                format!("Open Lane Detail ({rack_name}, voice slots, launch slots)"),
                format!("inspect detail lane {} {rack_name}", lane.name),
                "Lane",
                PaletteAction::InspectLane(lane.id),
            );
        }
        for m in &p.modulations {
            let node = self.node_name(m.node);
            let target = crate::links_ui::format_modulation_target(p, m.target);
            push(
                &mut entries,
                "MODULATION",
                format!("Open Modulation: {}", m.name),
                format!("{node} → {target}"),
                format!("open edit modulation automation {} {node} {target}", m.name),
                "2",
                PaletteAction::OpenModulation(m.id),
            );
        }

        entries
    }

    pub(crate) fn filtered_palette_count(&self, state: &PaletteState) -> usize {
        self.filtered_palette_entries(state).len()
    }

    fn filtered_palette_entries(&self, state: &PaletteState) -> Vec<PaletteEntry> {
        let mut ranked: Vec<(i32, usize, PaletteEntry)> = self
            .build_palette_entries()
            .into_iter()
            .enumerate()
            .filter_map(|(idx, entry)| {
                let extra = format!(
                    "{} {} {} {}",
                    entry.category, entry.detail, entry.keywords, entry.shortcut
                );
                let score = fuzzy_score(&state.query, &entry.label, &extra)?;
                Some((score + entry.priority, idx, entry))
            })
            .collect();

        if !state.query.trim().is_empty() {
            ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }

        ranked.into_iter().map(|(_, _, e)| e).collect()
    }

    pub(crate) fn palette_match_count(&self) -> usize {
        self.overlays
            .palette()
            .map_or(0, |s| self.filtered_palette_entries(s).len())
    }

    pub fn palette_view(&self) -> Option<PaletteView> {
        let state = self.overlays.palette()?;
        let entries = self.filtered_palette_entries(state);
        let cursor = if entries.is_empty() {
            0
        } else {
            state.cursor.min(entries.len() - 1)
        };
        let total_matches = entries.len();
        let items = entries
            .into_iter()
            .enumerate()
            .map(|(i, e)| PaletteItemView {
                category: e.category,
                category_tone: PaletteCategoryTone::for_category(e.category),
                label: e.label,
                detail: e.detail,
                shortcut: e.shortcut,
                selected: i == cursor,
            })
            .collect();
        Some(PaletteView {
            query: state.query.clone(),
            items,
            cursor,
            scroll_offset: state.scroll_offset,
            total_matches,
        })
    }

    pub(super) fn handle_palette(&mut self, key: KeyEvent) -> Result<Outcome> {
        let repeat = key.kind == KeyEventKind::Repeat;
        if key.modifiers.contains(KeyModifiers::ALT) {
            return Ok(Outcome::default());
        }
        if key.code == KeyCode::Esc {
            self.overlays.take_palette();
            self.status = "Action Palette closed".into();
            return Ok(Outcome::default());
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('u') => {
                    if let Some(p) = self.overlays.palette_mut() {
                        p.query.clear();
                        p.cursor = 0;
                        p.scroll_offset = None;
                    }
                    return Ok(Outcome::default());
                }
                KeyCode::Char('n') => {
                    self.move_palette_cursor(1);
                    return Ok(Outcome::default());
                }
                KeyCode::Char('p') => {
                    self.move_palette_cursor(-1);
                    return Ok(Outcome::default());
                }
                _ => return Ok(Outcome::default()),
            }
        }

        match key.code {
            KeyCode::Down | KeyCode::Tab => {
                self.move_palette_cursor(1);
                Ok(Outcome::default())
            }
            KeyCode::Up | KeyCode::BackTab => {
                self.move_palette_cursor(-1);
                Ok(Outcome::default())
            }
            KeyCode::Enter => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.activate_palette_selection()
            }
            KeyCode::Backspace => {
                if let Some(p) = self.overlays.palette_mut() {
                    p.query.pop();
                    p.cursor = 0;
                }
                Ok(Outcome::default())
            }
            KeyCode::Char(c) if !c.is_control() => {
                if let Some(p) = self.overlays.palette_mut() {
                    if p.query.len() < 2048 {
                        p.query.push(c);
                        p.cursor = 0;
                    }
                }
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn activate_palette_selection(&mut self) -> Result<Outcome> {
        let Some(state) = self.overlays.take_palette() else {
            return Ok(Outcome::default());
        };
        let entries = self.filtered_palette_entries(&state);
        if entries.is_empty() {
            let q = state.query.trim();
            if !q.is_empty() {
                self.status = format!("No matching action for '{q}'");
            }
            return Ok(Outcome::default());
        }

        let idx = state.cursor.min(entries.len().saturating_sub(1));
        let action = entries[idx].action.clone();
        self.execute_palette_action(action)
    }

    pub(crate) fn move_palette_cursor(&mut self, delta: isize) {
        let Some(state) = self.overlays.palette() else {
            return;
        };
        let len = self.filtered_palette_entries(state).len();
        if len == 0 {
            return;
        }
        if let Some(p) = self.overlays.palette_mut() {
            let next = (p.cursor as isize + delta).rem_euclid(len as isize) as usize;
            p.cursor = next;
            p.scroll_offset = None;
        }
    }

    fn execute_palette_action(&mut self, action: PaletteAction) -> Result<Outcome> {
        match action {
            PaletteAction::SongProperties { row, edit } => {
                self.open_song_properties(row, edit);
                Ok(Outcome::default())
            }
            PaletteAction::BrowsePresets => self.open_preset_browser(),
            PaletteAction::SavePreset => {
                self.open_save_preset_flow();
                Ok(Outcome::default())
            }
            PaletteAction::BrowseFilterGrooves => self.open_groove_browser(),
            PaletteAction::ForkFilterGroove => self.fork_active_filter_groove(),
            PaletteAction::SaveFilterGroove => self.begin_save_active_filter_groove(),
            PaletteAction::LoadFilterGrooveBank => {
                self.open_file_hub_for_groove_bank_load();
                Ok(Outcome::default())
            }
            PaletteAction::RenameRack => {
                let target = match self.detail {
                    Detail::Rack(r) => r,
                    _ => self.selected_rack(),
                };
                let RackRef::Rack(id) = target else {
                    bail!("Master rack cannot be renamed");
                };
                self.begin_rename_entity(value_editor::RenameEntity::Rack(id))
            }
            PaletteAction::DeleteRack => {
                let target = match self.detail {
                    Detail::Rack(r) => r,
                    _ => self.selected_rack(),
                };
                let RackRef::Rack(id) = target else {
                    bail!("Master rack cannot be deleted");
                };
                self.request_delete_rack(id)
            }
            PaletteAction::RenameEffect => {
                let id = match self.detail {
                    Detail::Effect(id) => Some(id),
                    _ => self.focused_effect_for_reorder().or_else(|| {
                        if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                            self.mixer_focused_insert(idx)
                        } else {
                            self.rack_chain(self.selected_rack()).first().map(|d| d.id)
                        }
                    }),
                }
                .context("Select or open an effect to rename")?;
                self.begin_rename_entity(value_editor::RenameEntity::Effect(id))
            }
            PaletteAction::RenameNode => {
                let id = self.selected_node.context("Select a node to rename")?;
                self.begin_rename_entity(value_editor::RenameEntity::Node(id))
            }
            PaletteAction::RenameLane => {
                let id = match self.detail {
                    Detail::Lane(id) => Some(id),
                    _ => self.selected_lane,
                }
                .context("Select a lane to rename")?;
                self.begin_rename_entity(value_editor::RenameEntity::Lane(id))
            }
            PaletteAction::ReloadSamples => self.apply(Action::ReloadSamples),
            PaletteAction::ReloadPresets => {
                self.reload_presets_with_status();
                Ok(Outcome::default())
            }
            PaletteAction::BrowseSamples => self.browse_samples(),
            PaletteAction::SampleAutoSlice => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_sample_deck_for(rack, zone, module)?;
                self.auto_slice_transients(rack, zone, module)
            }
            PaletteAction::SampleGridSlice => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_sample_deck_for(rack, zone, module)?;
                self.auto_slice_grid(rack, zone, module)
            }
            PaletteAction::SampleSliceToKit => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_slice_to_kit_picker(rack, zone, module)
            }
            PaletteAction::SampleWriteRiffMeta => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.apply(Action::WriteSampleRiffMetadata { rack, zone, module })
            }
            PaletteAction::SampleProcess(edit) => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_sample_deck_for(rack, zone, module)?;
                self.apply(Action::ProcessSample {
                    rack,
                    zone,
                    module,
                    edit,
                })
            }
            PaletteAction::GoDeck(kind) => self.focus_docked_deck(kind),
            PaletteAction::GoDevices(tab) => {
                self.open_devices_deck(tab);
                self.normalize_focus();
                Ok(Outcome::default())
            }
            PaletteAction::AudioPanic => self.apply(Action::AudioPanic),
            PaletteAction::RestartAudio => self.apply(Action::RestartAudio),
            PaletteAction::RescanAudio => self.apply(Action::RescanAudio),
            PaletteAction::GoRack => {
                let r = self.detail_rack().unwrap_or_else(|| self.selected_rack());
                self.open_rack(r)?;
                Ok(Outcome::default())
            }
            PaletteAction::ToggleOutputMonitor => self.apply(Action::SetMonitor {
                visible: !self.monitor_visible(),
            }),
            PaletteAction::ToggleJam => Ok(if self.is_jam() {
                self.leave_jam()
            } else {
                self.enter_jam()
            }),
            PaletteAction::ToggleStage => self.toggle_stage_key(),
            PaletteAction::KeepFocusedOverride => {
                if self.take_focused() {
                    self.keep_take_selection()
                } else {
                    let lane = self.focused_lane().context("Select a lane to keep")?;
                    self.keep_override(lane)
                }
            }
            PaletteAction::KeepAllOverrides => self.keep_all_overrides(),
            PaletteAction::KeepLiveValue { flatten } => {
                let target = self
                    .focused_live_value_target()
                    .context("No active live value to keep")?;
                self.apply(Action::KeepLiveValue { target, flatten })
            }
            PaletteAction::KeepAllLiveValues { flatten } => {
                self.apply(Action::KeepAllLiveValues { flatten })
            }
            PaletteAction::ReleaseLiveValues => self.apply(Action::ReleaseLiveValues),
            PaletteAction::ReleaseFocusedLane => {
                let lane = self.focused_lane().context("Select a lane to release")?;
                self.apply(Action::Release { lane, at: None })
            }
            PaletteAction::ReleaseAllLanes => self.apply(Action::ReleaseAll { at: None }),
            PaletteAction::LayoutPreset(n) => {
                self.apply_layout_preset(n);
                Ok(Outcome::default())
            }
            PaletteAction::ToggleZoom => {
                self.zoom_active();
                Ok(Outcome::default())
            }
            PaletteAction::ZoomViewIn => {
                self.zoom_view(1);
                Ok(Outcome::default())
            }
            PaletteAction::ZoomViewOut => {
                self.zoom_view(-1);
                Ok(Outcome::default())
            }
            PaletteAction::ZoomViewReset => {
                self.zoom_view_reset();
                Ok(Outcome::default())
            }
            PaletteAction::PlayPause => self.apply(Action::Play {
                playing: !self.live.playing,
            }),
            PaletteAction::Stop => self.apply(Action::Stop),
            PaletteAction::CueBar => self.begin_cue_bar_value_input(),
            PaletteAction::CancelAllPending => self.apply(Action::CancelPending { all: true }),
            PaletteAction::ToggleLoop => self.toggle_song_loop(),
            PaletteAction::ToggleFollow => self.apply(Action::ToggleFollow),
            PaletteAction::ToggleTakeArmed => self.apply(Action::ToggleTakeArmed),
            PaletteAction::DiscardTake => self.request_discard_take(),
            PaletteAction::CycleEndRule => self.set_end_rule(self.end_rule().next()),
            PaletteAction::BounceSelection => self.open_bounce_dialog(),
            PaletteAction::ToggleAudioRecord => self.apply(Action::ToggleAudioRecord),
            PaletteAction::OpenRecordDialog => self.open_record_dialog(),
            PaletteAction::CycleInputMonitor => self.apply(Action::CycleInputMonitor),
            PaletteAction::CreateNode => self.begin_create(),
            PaletteAction::DeriveNode => self.begin_authoring(Draft::derive(self.selected_node)),
            PaletteAction::VaryNode => {
                if let Some(pid) = match self.detail {
                    Detail::Placement(id) => Some(id),
                    _ if self.arrange_canvas_focused() => self.selected_placement,
                    _ => None,
                } {
                    return self.vary_for_placement(pid);
                }
                let base = self.selected_node.context("Select a node to vary")?;
                self.apply(Action::VaryNode { base, name: None })
            }
            PaletteAction::DetachNode => {
                let node = match self.selected_control().map(|c| c.target) {
                    Some(ControlTarget::Chain { node, .. }) => Some(node),
                    _ => self.selected_node,
                }
                .context("Select a Variation or derived node to detach")?;
                self.apply(Action::DetachNode { node, name: None })
            }
            PaletteAction::ForkNode => {
                let id = self.selected_node.context("Select a node to fork")?;
                let source = self.node(id).context("Node missing")?;
                let name = source.name_str().map(|orig| {
                    crate::unique_name_in(
                        &format!("{orig} fork"),
                        self.doc.project().nodes.iter().filter_map(Node::name_str),
                    )
                });
                self.apply(Action::ForkNode { source: id, name })
            }
            PaletteAction::FreezeNode => {
                let id = self.selected_node.context("Select a node to freeze")?;
                let node = self.node(id).context("Node missing")?;
                ensure!(
                    !matches!(
                        node.body,
                        NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. }
                    ),
                    "Node '{}' is already literal",
                    node.display_name()
                );
                self.begin_workflow(WorkflowKind::FreezeNode(id))
            }
            PaletteAction::DeleteNode => {
                let id = self.selected_node.context("Select a node to delete")?;
                self.request_delete_node(id)
            }
            PaletteAction::ToggleTransformBypass => {
                if let Some(res) = self.detail_toggle_chain_bypass() {
                    return res;
                }
                let id = self
                    .selected_node
                    .context("Select a transform stage to bypass")?;
                let node = self.node(id).context("Node missing")?;
                let NodeBody::Apply { op, bypassed, .. } = &node.body else {
                    bail!("'{}' is not a transform stage", node.display_name());
                };
                ensure!(op.can_bypass(), "{} cannot be bypassed", op.label());
                self.apply(Action::SetNodeBypass {
                    node: id,
                    bypassed: !bypassed,
                })
            }
            PaletteAction::AddControlTransform => {
                let site = self.active_chain_site().context(
                    "Select a placement, launchable, or Notes node to attach a Control transform",
                )?;
                self.begin_wrap_control(site, None)
            }
            PaletteAction::AddVelocityTransform => {
                let site = self.active_chain_site().context(
                    "Select a placement, launchable, or Notes node to wrap with Velocity",
                )?;
                self.begin_wrap_velocity(site)
            }
            PaletteAction::SetSectionConductor(section, slot) => match section {
                Some(section) => self.begin_param_value_input(
                    ParamAddress::Section { section, slot },
                    String::new(),
                ),
                None => self.open_section_conductor_slot_picker(slot),
            },
            PaletteAction::SetSongTimeSignature => {
                self.begin_song_time_signature_value_input(String::new())
            }
            PaletteAction::SetSectionTimeSignature(section) => {
                self.begin_section_time_signature_value_input(section, String::new())
            }
            PaletteAction::SetNoteSubStepOffset => self.begin_note_offset_value_input(),
            PaletteAction::PinSectionValue(section) => self.open_pin_section_value_picker(section),
            PaletteAction::PinInstanceValue(instance) => {
                self.open_pin_instance_value_picker(instance)
            }
            PaletteAction::SetPlacementContext(placement) => {
                self.open_placement_context_picker(placement)
            }
            PaletteAction::OpenInspect => {
                self.help_ui.overlay_scroll = 0;
                self.open_sheet_overlay(crate::state::ActiveOverlay::Inspect);
                self.status = "Inspect · ↑/↓ scroll · Esc close".into();
                Ok(Outcome::default())
            }
            PaletteAction::NewProject => self.request_new_project(),
            PaletteAction::Workflow(kind) => self.begin_workflow(kind),
            PaletteAction::QuickAddEffect(kind) => self.apply(Action::AddEffect {
                rack: self.selected_rack(),
                kind: kind.into(),
            }),
            PaletteAction::ClearMeters => self.apply(Action::ClearMeters { rack: None }),
            PaletteAction::OpenFileHub(tab) => {
                self.open_file_hub(tab);
                Ok(Outcome::default())
            }
            PaletteAction::SaveMidiProfileHub => {
                self.open_file_hub_for_midi_profile_save();
                Ok(Outcome::default())
            }
            PaletteAction::LoadMidiProfileHub => {
                self.open_file_hub_for_midi_profile_load();
                Ok(Outcome::default())
            }
            PaletteAction::OpenSettings => {
                self.open_settings_overlay();
                Ok(Outcome::default())
            }
            PaletteAction::OpenSettingsRow(row) => {
                let max = self.settings_row_targets().len().saturating_sub(1);
                self.settings_ui.cursor = row.index().min(max);
                self.settings_ui.editing_values = false;
                self.open_sheet_overlay(crate::state::ActiveOverlay::Settings);
                Ok(Outcome::default())
            }
            PaletteAction::ToggleKeyHints => {
                self.set_key_hints_visible(!self.view_state.tips);
                Ok(Outcome::default())
            }
            PaletteAction::ToggleTopBarCpu => {
                self.set_top_bar_cpu_visible(!self.config.show_top_bar_cpu);
                Ok(Outcome::default())
            }
            PaletteAction::CycleTopBarMeter => {
                self.cycle_top_bar_meter(1);
                Ok(Outcome::default())
            }
            PaletteAction::ToggleArrangeLaneMeters => {
                self.set_arrange_lane_meters_visible(!self.config.show_arrange_lane_meters);
                Ok(Outcome::default())
            }
            PaletteAction::SetTheme(theme) => {
                self.config.theme = theme;
                self.settings_ui.config_dirty = true;
                self.maybe_persist_config();
                self.status = format!("Theme → {}", theme.label());
                Ok(Outcome::default())
            }
            PaletteAction::OpenHelp => {
                self.open_help_overlay();
                Ok(Outcome::default())
            }
            PaletteAction::OpenAssets => {
                self.help_ui.overlay_scroll = 0;
                self.open_sheet_overlay(crate::state::ActiveOverlay::Assets);
                Ok(Outcome::default())
            }
            PaletteAction::Quit => Ok(self.request_quit()),
            PaletteAction::Undo => self.apply(Action::Undo),
            PaletteAction::Redo => self.apply(Action::Redo),
            PaletteAction::JumpSection(id) => {
                if self.doc.project().sections.iter().any(|s| s.id == id) {
                    let key_hint = self.section_key_char(id);
                    return self.trigger_section_jump_by_id(id, key_hint);
                }
                Ok(Outcome::default())
            }
            PaletteAction::LoopSection(id) => {
                if let Some(placed) = self.next_instance_of(id) {
                    self.arrange_ui.step = placed.start_step;
                    self.select_at_cursor();
                    return self.loop_section_at_cursor();
                }
                Ok(Outcome::default())
            }
            PaletteAction::PlaceSection(id) => self.apply(Action::PlaceSection {
                section: id,
                start_step: self
                    .doc
                    .project()
                    .bar_map()
                    .snap_bar_down(u64::from(self.arrange_ui.step))
                    as u32,
            }),
            PaletteAction::UnplaceSection(instance) => {
                self.apply(Action::UnplaceSection { instance })
            }
            PaletteAction::CaptureSection(id) => {
                let under_cursor = self
                    .section_at_cursor()
                    .is_some_and(|placed| placed.section == id);
                let at_step = (!under_cursor).then(|| {
                    self.doc
                        .project()
                        .bar_map()
                        .snap_bar_down(u64::from(self.arrange_ui.step)) as u32
                });
                self.apply(Action::CaptureSection {
                    section: id,
                    at_step,
                })
            }
            PaletteAction::DetachSection(id) => self.apply(Action::DetachSection {
                section: id,
                at_step: Some(self.arrange_ui.step),
            }),
            PaletteAction::OwnSectionBlock => {
                self.apply(Action::OwnSectionBlock { placement: None })
            }
            PaletteAction::RevertSectionBlock(placement) => {
                self.apply(Action::RevertSectionBlock { placement })
            }
            PaletteAction::SilenceLaneAtCursor => self.silence_lane_at_cursor(),
            PaletteAction::ToggleFoldSharedLanes => self.toggle_fold_shared_lanes(),
            PaletteAction::WrapTransform => self.wrap_active_target(),
            PaletteAction::ExtractRhythm => {
                let source = self
                    .active_node_for_extract()
                    .context("Select a Notes node to extract rhythm from")?;
                self.apply(Action::ExtractRhythm { source, name: None })
            }
            PaletteAction::ExtractContour => {
                let source = self
                    .active_node_for_extract()
                    .context("Select a Notes node to extract contour from")?;
                self.apply(Action::ExtractContour { source, name: None })
            }
            PaletteAction::OpenSection(id) => {
                self.open_section_detail(id, true);
                Ok(Outcome::default())
            }
            PaletteAction::OpenNode(id) => {
                self.select_node(id)?;
                self.go_to_deck(self.workspace_deck(Workspace::Pattern));
                Ok(Outcome::default())
            }
            PaletteAction::OpenRack(r) => {
                self.open_rack(r)?;
                Ok(Outcome::default())
            }
            PaletteAction::OpenEffect(id) => {
                self.open_effect(id)?;
                Ok(Outcome::default())
            }
            PaletteAction::OpenLane(id) => {
                ensure!(self.lane(id).is_some(), "Lane missing");
                self.push_back();
                self.selected_lane = Some(id);
                self.go_to_deck(self.workspace_deck(Workspace::Arrange));
                self.select_at_cursor();
                Ok(Outcome::default())
            }
            PaletteAction::InspectLane(id) => {
                self.open_lane(id)?;
                Ok(Outcome::default())
            }
            PaletteAction::OpenModulation(id) => {
                ensure!(
                    self.doc.project().modulations.iter().any(|m| m.id == id),
                    "Modulation missing"
                );
                self.begin_workflow(WorkflowKind::EditModulation(id))
            }
            PaletteAction::ReplacePlacement(id, what) => self.open_replace(id, what),
        }
    }
}
