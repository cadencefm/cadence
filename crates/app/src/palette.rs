//! Fuzzy Action Palette (`` ` `` / `Cmd+K` / `:` -> `ActiveOverlay::Palette`).
use super::*;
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
    pub shortcut: String,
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

/// Freeze action identities while the palette is open. Playback changes
/// must never reorder the rows under a pointer or a keyboard selection.
#[derive(Clone, Debug)]
pub(crate) struct PaletteState {
    pub list: crate::preview_browser::FilterPicker<PaletteEntry>,
    matches: Vec<usize>,
}

impl PaletteState {
    fn new(entries: Vec<PaletteEntry>, query: String) -> Self {
        let mut state = Self {
            list: crate::preview_browser::FilterPicker::new(entries, 0),
            matches: Vec::new(),
        };
        state.list.query = query;
        state.rank();
        state
    }

    pub(crate) fn len(&self) -> usize {
        self.matches.len()
    }

    fn rank(&mut self) {
        self.list.cursor = 0;
        self.list.scroll_offset = None;
        let query = self.list.query.trim().to_lowercase();
        if query.is_empty() {
            self.matches = (0..self.list.entries.len()).collect();
            return;
        }
        let mut ranked: Vec<_> = self
            .list
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                match_rank(&query, entry).map(|rank| (std::cmp::Reverse(rank), i))
            })
            .collect();
        ranked.sort_unstable();
        self.matches = ranked.into_iter().map(|(_, i)| i).collect();
    }
}

#[derive(Clone, Debug)]
enum PaletteAction {
    Static(crate::commands::StaticPaletteOp),
    SongProperties {
        row: song_props::SongPropRow,
        edit: bool,
    },
    BrowsePresets,
    SavePreset,
    BrowseFilterGrooves,
    RenameEntity(EntityRef),
    DeleteEntity(EntityRef),
    ToggleJam,
    ToggleStage,
    KeepLiveValue {
        flatten: bool,
    },
    KeepAllLiveValues {
        flatten: bool,
    },
    ReleaseLiveValues,
    PlayPause,
    SetSectionConductor(Option<Id>, ConductorSlotParam),
    SetSongTimeSignature,
    SetSectionTimeSignature(Id),
    SetNoteSubStepOffset,
    PinValue(PinScope),
    SetPlacementContext(Id),
    QuickAddEffect(&'static str),
    OpenSettingsRow(SettingsCoreRow),
    CycleTopBarMeter,
    ToggleArrangeLaneMeters,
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

#[derive(Clone, Debug)]
pub(crate) struct PaletteEntry {
    category: &'static str,
    label: String,
    detail: String,
    keywords: String,
    shortcut: String,
    priority: i32,
    action: PaletteAction,
}

/// Derive shortcuts from the same bindings and tagged petals that dispatch inputs.
/// Resolve the rings once per palette projection, including any nested sub-rings.
pub(crate) struct ShortcutIndex {
    scope: commands::NormalScope,
    radial: Vec<(RadialCommand, String)>,
}

impl ShortcutIndex {
    fn key(&self, verb: commands::NormalVerb) -> Option<String> {
        commands::NORMAL_BINDINGS
            .iter()
            .find(|b| b.verb == verb && b.scope.matches(self.scope))
            .map(|b| match b.key {
                KeyCode::Char(' ') => "Space".to_string(),
                KeyCode::Char(ch) => ch.to_ascii_uppercase().to_string(),
                _ => format_key_stroke(b.key, KeyModifiers::NONE),
            })
    }

    fn chord(verb: commands::ChordVerb) -> Option<String> {
        let b = commands::CHORD_BINDINGS.iter().find(|b| b.verb == verb)?;
        let mut mods = KeyModifiers::CONTROL;
        if b.scope.modifier == commands::ChordMod::CtrlShift {
            mods |= KeyModifiers::SHIFT;
        }
        Some(format_key_stroke(b.key, mods))
    }

    pub(crate) fn new(app: &App) -> Self {
        use commands::NormalVerb;
        let mut index = Self {
            scope: app.normal_scope(),
            radial: Vec::new(),
        };
        for (leader, verb) in [
            (RadialLeader::Go, NormalVerb::OpenGoPie),
            (RadialLeader::Transport, NormalVerb::OpenTransportPie),
            (RadialLeader::Window, NormalVerb::OpenLayoutPie),
            (RadialLeader::Lens, NormalVerb::OpenLensPie),
        ] {
            if let Some(key) = index.key(verb) {
                index.add(&key, app.build_leader_radial_ring(leader).petals);
            }
        }
        if let Some(key) = index.key(NormalVerb::OpenTargetPie) {
            index.add(
                &key,
                app.build_radial_ring(app.radial_target_from_focus()).petals,
            );
        }
        index
    }

    fn add(&mut self, prefix: &str, petals: Vec<RadialPetal>) {
        for petal in petals {
            let Some(tag) = petal.tag else { continue };
            let path = format!("{prefix} → {}", tag.to_ascii_uppercase());
            match petal.kind {
                RadialPetalKind::Action { command, .. } => self.radial.push((command, path)),
                RadialPetalKind::SubRing { petals, .. } => self.add(&path, petals),
                _ => {}
            }
        }
    }

    pub(crate) fn label(&self, op: commands::StaticPaletteOp) -> String {
        use commands::{ChordVerb as C, NormalVerb as N, StaticPaletteOp as Op};
        let direct = match op {
            Op::GoDeck(DeckKind::Arrange) => self.key(N::FocusArrange),
            Op::GoDeck(DeckKind::Pattern) => self.key(N::FocusPattern),
            Op::GoDeck(DeckKind::Rack) => self.key(N::FocusRack),
            Op::GoDeck(DeckKind::Mixer) => self.key(N::FocusMixer),
            Op::GoDeck(DeckKind::Sample) => self.key(N::FocusSample),
            Op::ToggleLoop => self.key(N::ToggleSongLoop),
            Op::OpenHelp => self.key(N::OpenHelp),
            Op::MidiLearn => self.key(N::MidiLearn),
            Op::OpenFileHub(FileHubTab::Quick) => Self::chord(C::OpenFileHubQuick),
            Op::OpenFileHub(FileHubTab::Save) => Self::chord(C::OpenSaveAs),
            Op::OpenFileHub(FileHubTab::Export) => Self::chord(C::OpenExport),
            Op::BrowseSamples => Self::chord(C::BrowseSamples),
            Op::OpenSettings => Self::chord(C::OpenSettings),
            Op::NewProject => Self::chord(C::NewProject),
            Op::Quit => Self::chord(C::Quit),
            Op::Undo => Self::chord(C::Undo),
            Op::Redo => Self::chord(C::Redo),
            Op::CreateNode => Self::chord(C::BeginCreate),
            Op::ZoomViewIn => Self::chord(C::ZoomIn),
            Op::ZoomViewOut => Self::chord(C::ZoomOut),
            Op::ZoomViewReset => Self::chord(C::ZoomReset),
            _ => None,
        };
        let radial = match op {
            Op::GoDeck(kind) => Some(RadialCommand::GoDeck(kind)),
            Op::Transport(cmd) => Some(RadialCommand::Transport(cmd)),
            Op::LayoutPreset(n) => Some(RadialCommand::WindowLayoutPreset(n)),
            Op::ToggleZoom => Some(RadialCommand::WindowZoomActive),
            Op::ToggleOutputMonitor => Some(RadialCommand::GoDeck(DeckKind::Output)),
            Op::ZoomViewIn => Some(RadialCommand::WindowZoomView(1)),
            Op::ZoomViewOut => Some(RadialCommand::WindowZoomView(-1)),
            Op::ZoomViewReset => Some(RadialCommand::WindowZoomViewReset),
            Op::OpenSettings => Some(RadialCommand::OpenSettings),
            Op::OpenHelp => Some(RadialCommand::OpenHelp),
            Op::BrowseSamples => Some(RadialCommand::BrowseSamples),
            Op::OpenFileHub(FileHubTab::Quick) => Some(RadialCommand::OpenFileHub),
            _ => None,
        };
        let path = radial.and_then(|cmd| {
            self.radial
                .iter()
                .find(|(c, _)| *c == cmd)
                .map(|(_, path)| path)
        });
        match (direct, path) {
            (Some(key), Some(path)) => format!("{key} · {path}"),
            (Some(key), None) => key,
            (None, Some(path)) => path.clone(),
            (None, None) => self
                .radial
                .iter()
                .find_map(|(command, path)| {
                    use RadialCommand as R;
                    let matches = match (op, command) {
                        (Op::SampleAutoSlice, R::SampleDetectTransients { .. })
                        | (Op::SampleGridSlice, R::SampleEqualGridSlice { .. })
                        | (Op::SampleSliceToKit, R::SampleBuildPadKit { .. })
                        | (Op::SampleWriteRiffMeta, R::SampleWriteRiff { .. })
                        | (Op::FreezeNode, R::FreezeNode { .. })
                        | (Op::DiscardTake, R::DiscardTake)
                        | (Op::RescanAudio, R::DevicesRescan)
                        | (Op::RestartAudio, R::DevicesRestartAudio)
                        | (Op::AudioPanic, R::DevicesAudioPanic) => true,
                        (Op::SampleProcess(action), R::SampleProcess { op, .. }) => action == *op,
                        (Op::GoDevices(tab), R::SetDevicesTab(active)) => tab == *active,
                        _ => false,
                    };
                    matches.then(|| path.clone())
                })
                .unwrap_or_default(),
        }
    }
}

/// Lexicographic ranking keeps even a long fuzzy match below a direct title hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MatchBand {
    Subtitle,
    Badge,
    Subsequence,
    AllTokens,
    Substring,
    WordBoundary,
    Prefix,
    Exact,
}

fn match_rank(query: &str, entry: &PaletteEntry) -> Option<(MatchBand, i32)> {
    use MatchBand::*;
    let label = entry.label.to_lowercase();
    let band = if label == query {
        Exact
    } else if label.starts_with(query) {
        Prefix
    } else if label.match_indices(query).any(|(i, _)| {
        label[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    }) {
        WordBoundary
    } else if label.contains(query) {
        Substring
    } else if query.split_whitespace().all(|t| label.contains(t)) {
        AllTokens
    } else if query
        .split_whitespace()
        .all(|t| score_token(t, &label).is_some())
    {
        Subsequence
    } else {
        let badges = format!(
            "{label} {} {}",
            entry.category.to_lowercase(),
            entry.shortcut.to_lowercase()
        );
        if query.split_whitespace().all(|t| badges.contains(t)) {
            Badge
        } else {
            let extra = format!(
                "{badges} {} {}",
                entry.keywords.to_lowercase(),
                entry.detail.to_lowercase()
            );
            if !query
                .split_whitespace()
                .all(|t| score_token(t, &extra).is_some())
            {
                return None;
            }
            Subtitle
        }
    };
    let relevance = query
        .split_whitespace()
        .filter_map(|t| score_token(t, &label))
        .sum::<i32>();
    Some((band, relevance + entry.priority))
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
        self.status.clear();
        self.input.count = None;
        let palette = PaletteState::new(self.build_palette_entries(), initial);
        self.overlays.open_palette(Box::new(palette));
    }

    fn focused_live_value_target(&self) -> Option<ParamRef> {
        if let Some(ControlTarget::Param(addr)) = self.selected_control().map(|c| c.target) {
            if self.session.performance().live_value(addr).is_some() {
                return Some(addr);
            }
        }
        if let Some(addr) = self.focused_param_address() {
            if self.session.performance().live_value(addr).is_some() {
                return Some(addr);
            }
        }
        self.session
            .performance()
            .live_values()
            .last()
            .map(|(addr, _)| *addr)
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
            action: PaletteAction,
        ) {
            entries.push(PaletteEntry {
                category,
                label: label.into(),
                detail: detail.into(),
                keywords: keywords.into(),
                shortcut: String::new(),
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
                p.bpm.as_f64(),
                song_root,
                scale_label(&p.scale),
                p.bars.get()
            ),
            "project properties tempo bpm key scale bars end rule timing",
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
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::KeyRoot,
                edit: false,
            },
        );
        push(
            &mut entries,
            "SONG",
            "Set Tempo (BPM)",
            format!("Currently {:.1} BPM", p.bpm.as_f64()),
            "song tempo bpm speed",
            PaletteAction::SongProperties {
                row: song_props::SongPropRow::Tempo,
                edit: false,
            },
        );
        push(
            &mut entries,
            "SONG",
            "Set Song Length (Bars)",
            format!("Currently {} bars", p.bars.get()),
            "song length bars arrangement duration",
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
                let voice = r.voice_patch();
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
            PaletteAction::SavePreset,
        );
        let active_rack_target = match self.detail() {
            Detail::Rack(r) => r,
            _ => self.selected_rack(),
        };
        push(
            &mut entries,
            "SOUND",
            "Rename Sound Rack",
            format!("Rename {active_rack_label}"),
            "rename rack instrument channel sound bus strip",
            PaletteAction::RenameEntity(EntityRef::Rack(active_rack_target)),
        );
        push(
            &mut entries,
            "SOUND",
            "Delete Sound Rack",
            format!("Delete {active_rack_label} (with dependency confirmation)"),
            "delete remove rack instrument channel bus sound",
            PaletteAction::DeleteEntity(EntityRef::Rack(active_rack_target)),
        );
        // Static commands from the authoritative declarative `COMMANDS` registry
        let shortcuts = ShortcutIndex::new(self);
        for spec in crate::commands::COMMANDS {
            entries.push(PaletteEntry {
                category: spec.category,
                label: spec.label.to_owned(),
                detail: spec.detail.to_owned(),
                keywords: format!("{} {}", spec.id, spec.keywords),
                shortcut: String::new(),
                priority: spec.priority,
                action: PaletteAction::Static(spec.op),
            });
        }

        // 3. Transport & Takes
        push(
            &mut entries,
            "TRANSPORT",
            if self.session.performance().playing {
                "Pause Playback"
            } else {
                "Play Song"
            },
            "Toggle song playback",
            "play pause transport start",
            PaletteAction::PlayPause,
        );
        push(
            &mut entries,
            "TRANSPORT",
            if self.session.takes().armed {
                "Disarm Take Recording"
            } else {
                "Arm Take Recording"
            },
            "Toggle take recording on playback",
            "arm take disarm record performance",
            PaletteAction::Static(commands::StaticPaletteOp::Transport(
                TransportCommand::ToggleTakeArmed,
            )),
        );
        push(
            &mut entries,
            "TRANSPORT",
            "Cycle Song End Rule",
            format!("Currently {:?}", p.end),
            "end rule loop stop continue",
            PaletteAction::Static(commands::StaticPaletteOp::Transport(
                TransportCommand::CycleEndRule,
            )),
        );

        // 4. Authoring & Mixing Workflows
        if let Some(pid) = self.selected_placement() {
            push(
                &mut entries,
                "AUTHOR",
                "Replace Placement Node",
                "Swap the node played by the focused placement",
                "replace placement node pattern swap",
                PaletteAction::ReplacePlacement(pid, verbs::Replace::Node),
            );
            push(
                &mut entries,
                "AUTHOR",
                "Replace Placement Sound Rack",
                "Swap the Voice Rack played by the focused placement's lane",
                "replace placement rack instrument sound swap",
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
            PaletteAction::ExtractContour,
        );
        let bar_map = p.bar_map();
        let silence_detail = self
            .selected_lane()
            .and_then(|id| self.lane(id))
            .map_or_else(
                || "Silence the focused Arrange lane over the highlighted block or section".into(),
                |lane| {
                    format!(
                        "Toggle silence on '{}' at bar {}",
                        lane.name,
                        bar_map
                            .bar_at_step(u64::from(self.workspace.arrange().step))
                            .bar
                            + 1
                    )
                },
            );
        push(
            &mut entries,
            "ARRANGE",
            "Silence Lane at Cursor",
            silence_detail,
            "silence lane mute gap block rest section override arrange",
            PaletteAction::SilenceLaneAtCursor,
        );
        let fold_detail = self
            .selected_lane()
            .and_then(|id| self.lane(id))
            .and_then(|lane| {
                self.lane_racks(lane).into_iter().find_map(|rack_id| {
                    let count = self.shared_rack_lanes(rack_id).len();
                    (count >= 2).then(|| {
                        let rack_name = self.rack(rack_id).map_or("Rack", |r| r.name.as_str());
                        if self.workspace.arrange().folded_racks.contains(&rack_id) {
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
            PaletteAction::Static(crate::commands::StaticPaletteOp::Workflow(
                WorkflowKind::Effect,
            )),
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
            PaletteAction::BrowseFilterGrooves,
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
            PaletteAction::ToggleJam,
        );
        push(
            &mut entries,
            "LIVE",
            if self.session.is_staging() {
                "Fire / Finish Staged Changes"
            } else {
                "Stage Live Changes"
            },
            "Start synchronized multi-lane staging or open Stage finish prompt",
            "stage staging fire synchronized live launch",
            PaletteAction::ToggleStage,
        );
        let live_val_count = self.session.performance().live_values().len();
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
            PaletteAction::ReleaseLiveValues,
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
            PaletteAction::OpenSettingsRow(SettingsCoreRow::DefaultScale),
        );
        if self.can_edit_current_node_notes() {
            push(
                &mut entries,
                "AUTHOR",
                "Set Note Sub-Step Offset",
                format!(
                    "Set exact micro-timing offset on step {} (e.g. 1/3, 1/2, 2/3, 3/4, 0.15)",
                    self.workspace.pattern_state().cursor + 1
                ),
                "substep offset micro timing flam triplet swing nudge fraction pattern note",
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
                PaletteAction::OpenSection(sec.id),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Jump Section: {}", sec.name),
                format!("{len_bars} bars · {placed}"),
                format!("jump section goto {}", sec.name),
                PaletteAction::JumpSection(sec.id),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Loop Section: {}", sec.name),
                format!("Loop its next {len_bars} bars · {placed}"),
                format!("loop section repeat {}", sec.name),
                PaletteAction::LoopSection(sec.id),
            );
            // What can be done with the section at the Arrange cursor's bar.
            let here = bar_map
                .bar_at_step(u64::from(self.workspace.arrange().step))
                .bar
                + 1;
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
                    PaletteAction::CaptureSection(sec.id),
                );
                if self.section_block_at_cursor().is_some() {
                    push(
                        &mut entries,
                        "SECTION",
                        format!("Make This Block This {}'s Own", sec.name),
                        "Edits then stay on this instance only; Scope or x reverts to every instance",
                        format!("own vary override instance block {}", sec.name),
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
                        PaletteAction::RevertSectionBlock(block.id()),
                    );
                }
                push(
                    &mut entries,
                    "SECTION",
                    format!("Pin Parameter on Instance: {} @ bar {placed_bar}", sec.name),
                    "Pin any sound or score parameter override for this section instance only",
                    format!("pin value parameter override instance section {}", sec.name),
                    PaletteAction::PinValue(PinScope::Instance(placed_here.instance)),
                );
                push(
                    &mut entries,
                    "SECTION",
                    format!("Detach Section Here: {}", sec.name),
                    "These bars become the song's own placements again",
                    format!("detach section unfold edit {}", sec.name),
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
                    PaletteAction::UnplaceSection(placed_here.instance),
                );
            } else {
                push(
                    &mut entries,
                    "SECTION",
                    format!("Place Section Here: {}", sec.name),
                    format!("Another instance at bar {here} · {placed}"),
                    format!("place section instance repeat {}", sec.name),
                    PaletteAction::PlaceSection(sec.id),
                );
                push(
                    &mut entries,
                    "SECTION",
                    format!("Redefine Section From Here: {}", sec.name),
                    format!("It becomes what bar {here} onward plays, and is placed here"),
                    format!("capture redefine section from {}", sec.name),
                    PaletteAction::CaptureSection(sec.id),
                );
            }
            push(
                &mut entries,
                "SECTION",
                format!("Pin Parameter on Section: {}", sec.name),
                "Pin any sound or score parameter value across every instance of this section",
                format!("pin value parameter section conductor {}", sec.name),
                PaletteAction::PinValue(PinScope::Section(sec.id)),
            );
            push(
                &mut entries,
                "SECTION",
                format!("Set Section Tempo: {}", sec.name),
                sec.conductor.tempo.map_or_else(
                    || format!("Currently inherited ({:.1} BPM)", p.bpm.as_f64()),
                    |t| format!("Currently {t:.1} BPM"),
                ),
                format!("set section tempo bpm {}", sec.name),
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
                PaletteAction::OpenNode(node.id),
            );
        }
        for r_ref in self.all_racks() {
            let rack_name = self.rack_name(r_ref).to_string();
            let detail = match r_ref {
                RackRef::Master => format!("Master Rack · {} FX", p.master.chain.len()),
                RackRef::Rack(rid) => self.rack(rid).map_or_else(
                    || "Rack".into(),
                    |r| match r.voice_patch() {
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
                            r.role().label(),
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
                PaletteAction::OpenLane(lane.id),
            );
            push(
                &mut entries,
                "LANE",
                format!("Inspect Lane: {}", lane.name),
                format!("Open Lane Detail ({rack_name}, voice slots, launch slots)"),
                format!("inspect detail lane {} {rack_name}", lane.name),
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
                PaletteAction::OpenModulation(m.id),
            );
        }

        for entry in &mut entries {
            use commands::{ChordVerb, NormalVerb};
            entry.shortcut = match entry.action {
                PaletteAction::Static(op) => shortcuts.label(op),
                PaletteAction::PlayPause => {
                    shortcuts.key(NormalVerb::TogglePlay).unwrap_or_default()
                }
                PaletteAction::ToggleJam => {
                    ShortcutIndex::chord(ChordVerb::ToggleJam).unwrap_or_default()
                }
                PaletteAction::SongProperties { edit: false, .. } => {
                    ShortcutIndex::chord(ChordVerb::OpenSongProperties).unwrap_or_default()
                }
                _ => String::new(),
            };
        }
        entries
    }

    pub fn palette_view(&self) -> Option<PaletteView> {
        let state = self.overlays.palette()?;
        let list = &state.list;
        let cursor = list.cursor;
        let items = state
            .matches
            .iter()
            .enumerate()
            .map(|(i, &index)| {
                let entry = &list.entries[index];
                PaletteItemView {
                    category: entry.category,
                    category_tone: PaletteCategoryTone::for_category(entry.category),
                    label: entry.label.clone(),
                    detail: entry.detail.clone(),
                    shortcut: entry.shortcut.clone(),
                    selected: i == cursor,
                }
            })
            .collect();
        Some(PaletteView {
            query: list.query.clone(),
            items,
            cursor,
            scroll_offset: list.scroll_offset,
            total_matches: state.len(),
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
                        p.list.query.clear();
                        p.rank();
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
                    p.list.query.pop();
                    p.rank();
                }
                Ok(Outcome::default())
            }
            KeyCode::Char(c) if !c.is_control() => {
                if let Some(p) = self.overlays.palette_mut() {
                    if p.list.query.len() < 2048 {
                        p.list.query.push(c);
                        p.rank();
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
        let Some(&index) = state.matches.get(state.list.cursor) else {
            let q = state.list.query.trim();
            if !q.is_empty() {
                self.status = format!("No matching action for '{q}'");
            }
            return Ok(Outcome::default());
        };
        let mut list = state.list;
        self.execute_palette_action(list.entries.swap_remove(index).action)
    }

    pub(crate) fn move_palette_cursor(&mut self, delta: isize) {
        if let Some(state) = self.overlays.palette_mut() {
            if state.len() > 0 {
                state.list.cursor =
                    (state.list.cursor as isize + delta).rem_euclid(state.len() as isize) as usize;
                state.list.scroll_offset = None;
            }
        }
    }

    fn execute_static_palette_op(
        &mut self,
        op: crate::commands::StaticPaletteOp,
    ) -> Result<Outcome> {
        use crate::commands::StaticPaletteOp as Op;
        match op {
            Op::MidiLearn => Ok(self.toggle_midi_learn()),
            Op::QuickAddLane => self.quick_add_lane(),
            Op::ToggleMidiRecord => Ok(self.toggle_midi_record()),
            Op::ForkFilterGroove => self.fork_active_filter_groove(),
            Op::SaveFilterGroove => self.begin_save_active_filter_groove(),
            Op::LoadFilterGrooveBank => {
                self.open_file_hub_for_groove_bank_load();
                Ok(Outcome::default())
            }
            Op::RenameEffect => {
                let id = match self.detail() {
                    Detail::Effect(id) => Some(id),
                    _ => self.focused_effect_for_reorder().or_else(|| {
                        if let MixerSlot::Insert(idx) = self.workspace.view().mixer_slot {
                            self.mixer_focused_insert(idx)
                        } else {
                            self.rack_chain(self.selected_rack()).first().map(|d| d.id)
                        }
                    }),
                }
                .context("Select or open an effect to rename")?;
                self.begin_rename_entity(EntityRef::Effect(id))
            }
            Op::RenameNode => {
                let id = self.selected_node().context("Select a node to rename")?;
                self.begin_rename_entity(EntityRef::Node(id))
            }
            Op::RenameLane => {
                let id = self.selected_lane().context("Select a lane to rename")?;
                self.begin_rename_entity(EntityRef::Lane(id))
            }
            Op::ReloadSamples => Ok(self.apply_reload_samples()),
            Op::ReloadPresets => {
                self.reload_presets_with_status();
                Ok(Outcome::default())
            }
            Op::BrowseSamples => self.browse_samples(),
            Op::SampleAutoSlice => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_sample_deck_for(rack, zone, module)?;
                self.auto_slice_transients(rack, zone, module)
            }
            Op::SampleGridSlice => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_sample_deck_for(rack, zone, module)?;
                self.auto_slice_grid(rack, zone, module)
            }
            Op::SampleSliceToKit => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_slice_to_kit_picker(rack, zone, module)
            }
            Op::SampleWriteRiffMeta => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.apply_write_sample_riff_metadata(rack, zone, module)
            }
            Op::SampleProcess(edit) => {
                let (rack, zone, module) = self
                    .resolve_sample_deck_target()
                    .context("No Sampler Rack in project")?;
                self.open_sample_deck_for(rack, zone, module)?;
                self.apply_process_sample(rack, zone, module, edit)
            }
            Op::Transport(command) => self.execute_transport(command),
            Op::ToggleForm => {
                if self.layout().find_kind(DeckKind::Arrange).is_none() {
                    self.open_deck(DeckKind::Arrange)?;
                }
                if let Some(tile) = self.layout().active_tile_id_for_kind(DeckKind::Arrange) {
                    self.toggle_tile_form(tile);
                }
                Ok(Outcome::default())
            }
            Op::GoDeck(kind) => self.focus_docked_deck(kind),
            Op::GoDevices(tab) => {
                self.open_devices_deck(tab);
                self.normalize_focus();
                Ok(Outcome::default())
            }
            Op::AudioPanic => self.apply_audio_panic(),
            Op::RestartAudio => self.apply_restart_audio(),
            Op::RescanAudio => self.apply_rescan_audio(),
            Op::ToggleOutputMonitor => self.set_monitor_visible(!self.monitor_visible()),
            Op::KeepFocusedOverride => {
                if self.take_focused() {
                    self.keep_take_selection()
                } else {
                    let lane = self.focused_lane().context("Select a lane to keep")?;
                    self.keep_override(lane)
                }
            }
            Op::KeepAllOverrides => self.keep_all_overrides(),
            Op::ReleaseFocusedLane => {
                let lane = self.focused_lane().context("Select a lane to release")?;
                self.release_lane(lane, None)
            }
            Op::ReleaseAllLanes => self.release_all(None),
            Op::LayoutPreset(n) => {
                self.apply_layout_preset(n);
                Ok(Outcome::default())
            }
            Op::ToggleZoom => {
                self.toggle_zoom();
                Ok(Outcome::default())
            }
            Op::ZoomViewIn => {
                self.zoom_view(1);
                Ok(Outcome::default())
            }
            Op::ZoomViewOut => {
                self.zoom_view(-1);
                Ok(Outcome::default())
            }
            Op::ZoomViewReset => {
                self.zoom_view_reset();
                Ok(Outcome::default())
            }
            Op::ToggleLoop => self.toggle_song_loop(),
            Op::DiscardTake => self.request_discard_take(),
            Op::CreateNode => self.begin_create(),
            Op::DeriveNode => self.begin_authoring(Draft::derive(self.selected_node())),
            Op::VaryNode => {
                if self.arrange_canvas_focused() {
                    if let Some(pid) = self.selected_placement() {
                        return self.vary_for_placement(pid);
                    }
                }
                let base = self.selected_node().context("Select a node to vary")?;
                self.apply_vary_node(base, None)
            }
            Op::DetachNode => {
                let node = match self.selected_control().map(|c| c.target) {
                    Some(ControlTarget::Chain { node, .. }) => Some(node),
                    _ => self.selected_node(),
                }
                .context("Select a Variation or derived node to detach")?;
                self.apply_detach_node(node, None)
            }
            Op::ForkNode => {
                let id = self.selected_node().context("Select a node to fork")?;
                let source = self.node(id).context("Node missing")?;
                let name = source.name_str().map(|orig| {
                    crate::unique_name_in(
                        &format!("{orig} fork"),
                        self.doc.project().nodes.iter().filter_map(Node::name_str),
                    )
                });
                self.apply_fork_node(id, name, None)
            }
            Op::FreezeNode => {
                let id = self.selected_node().context("Select a node to freeze")?;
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
            Op::DeleteNode => {
                let id = self.selected_node().context("Select a node to delete")?;
                self.request_delete_entity(EntityRef::Node(id))
            }
            Op::ToggleTransformBypass => {
                if let Some(res) = self.detail_toggle_chain_bypass() {
                    return res;
                }
                let id = self
                    .selected_node()
                    .context("Select a transform stage to bypass")?;
                self.toggle_entity_bypass(EntityRef::Node(id))
            }
            Op::AddControlTransform => {
                let site = self.active_chain_site().context(
                    "Select a placement, launchable, or Notes node to attach a Control transform",
                )?;
                self.begin_wrap_control(site, None)
            }
            Op::AddVelocityTransform => {
                let site = self.active_chain_site().context(
                    "Select a placement, launchable, or Notes node to wrap with Velocity",
                )?;
                self.begin_wrap_velocity(site)
            }
            Op::WrapTransform => self.wrap_active_target(),
            Op::OpenInspect => {
                self.open_card_overlay(OverlayCard::Inspect, 0);
                Ok(Outcome::default())
            }
            Op::NewProject => self.request_new_project(),
            Op::Workflow(kind) => self.begin_workflow(kind),
            Op::OpenFileHub(tab) => {
                self.open_file_hub(tab);
                Ok(Outcome::default())
            }
            Op::SaveMidiProfileHub => {
                self.open_file_hub_for_midi_profile_save();
                Ok(Outcome::default())
            }
            Op::LoadMidiProfileHub => {
                self.open_file_hub_for_midi_profile_load();
                Ok(Outcome::default())
            }
            Op::OpenSettings => {
                self.open_settings_overlay();
                Ok(Outcome::default())
            }
            Op::SetTheme(theme) => {
                self.config.theme = theme;
                self.maybe_persist_config();
                self.status = format!("Theme → {}", theme.label());
                Ok(Outcome::default())
            }
            Op::OpenHelp => {
                self.open_help_overlay();
                Ok(Outcome::default())
            }
            Op::OpenAssets => {
                self.open_card_overlay(OverlayCard::Assets, 0);
                Ok(Outcome::default())
            }
            Op::Quit => Ok(self.request_quit()),
            Op::Undo => self.undo(),
            Op::Redo => self.redo(),
        }
    }

    fn execute_palette_action(&mut self, action: PaletteAction) -> Result<Outcome> {
        match action {
            PaletteAction::Static(op) => self.execute_static_palette_op(op),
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
            PaletteAction::RenameEntity(entity) => self.begin_rename_entity(entity),
            PaletteAction::DeleteEntity(entity) => self.request_delete_entity(entity),
            PaletteAction::ToggleJam => Ok(if self.is_jam() {
                self.leave_jam()
            } else {
                self.enter_jam()
            }),
            PaletteAction::ToggleStage => self.toggle_stage_key(),
            PaletteAction::KeepLiveValue { flatten } => {
                let target = self
                    .focused_live_value_target()
                    .context("No active live value to keep")?;
                self.keep_live_value(target, flatten)
            }
            PaletteAction::KeepAllLiveValues { flatten } => self.keep_all_live_values(flatten),
            PaletteAction::ReleaseLiveValues => self.release_live_values(),
            PaletteAction::PlayPause => self.apply_play(!self.session.performance().playing),
            PaletteAction::SetSectionConductor(section, slot) => match section {
                Some(section) => {
                    self.begin_param_value_input(ParamRef::Section { section, slot }, String::new())
                }
                None => self.open_section_conductor_slot_picker(slot),
            },
            PaletteAction::SetSongTimeSignature => {
                self.begin_song_time_signature_value_input(String::new())
            }
            PaletteAction::SetSectionTimeSignature(section) => {
                self.begin_section_time_signature_value_input(section, String::new())
            }
            PaletteAction::SetNoteSubStepOffset => self.begin_note_offset_value_input(),
            PaletteAction::PinValue(scope) => self.open_pin_value_picker(scope),
            PaletteAction::SetPlacementContext(placement) => {
                self.open_placement_context_picker(placement)
            }
            PaletteAction::QuickAddEffect(kind) => {
                self.apply_add_effect(self.selected_rack(), kind.into())
            }
            PaletteAction::OpenSettingsRow(row) => {
                self.open_settings_row(row);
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
            PaletteAction::JumpSection(id) => {
                if self.doc.project().sections.iter().any(|s| s.id == id) {
                    let key_hint = self.section_key_char(id);
                    return self.trigger_section_jump_by_id(id, key_hint);
                }
                Ok(Outcome::default())
            }
            PaletteAction::LoopSection(id) => {
                if let Some(placed) = self.next_instance_of(id) {
                    self.workspace.arrange_mut().step = placed.start_step;
                    self.select_at_cursor();
                    return self.loop_section_at_cursor();
                }
                Ok(Outcome::default())
            }
            PaletteAction::PlaceSection(id) => self.apply_place_section(
                id,
                self.doc
                    .project()
                    .bar_map()
                    .snap_bar_down(u64::from(self.workspace.arrange().step)) as u32,
            ),
            PaletteAction::UnplaceSection(instance) => self.apply_unplace_section(instance),
            PaletteAction::CaptureSection(id) => {
                let under_cursor = self
                    .section_at_cursor()
                    .is_some_and(|placed| placed.section == id);
                let at_step = (!under_cursor).then(|| {
                    self.doc
                        .project()
                        .bar_map()
                        .snap_bar_down(u64::from(self.workspace.arrange().step))
                        as u32
                });
                self.capture_section(id, at_step)
            }
            PaletteAction::DetachSection(id) => {
                self.detach_section(id, Some(self.workspace.arrange().step))
            }
            PaletteAction::OwnSectionBlock => self.own_section_block(None),
            PaletteAction::RevertSectionBlock(placement) => self.revert_section_block(placement),
            PaletteAction::SilenceLaneAtCursor => self.silence_lane_at_cursor(),
            PaletteAction::ToggleFoldSharedLanes => self.toggle_fold_shared_lanes(),
            PaletteAction::ExtractRhythm => {
                let source = self
                    .active_node_for_extract()
                    .context("Select a Notes node to extract rhythm from")?;
                self.apply_extract_rhythm(source, None)
            }
            PaletteAction::ExtractContour => {
                let source = self
                    .active_node_for_extract()
                    .context("Select a Notes node to extract contour from")?;
                self.apply_extract_contour(source, None)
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
                self.workspace.select_lane(Some(id));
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

#[cfg(test)]
mod ranking_tests {
    use super::*;

    #[test]
    fn title_match_bands_dominate_other_metadata() {
        let app = App::new_in_memory(Project::demo(), "palette.json".into()).unwrap();
        let mut entry = app.build_palette_entries().remove(0);
        let mut previous = None;
        for (label, shortcut, detail) in [
            ("bass note", "", ""),
            ("Bass Note level", "", ""),
            ("Move bass note", "", ""),
            ("Subbass note", "", ""),
            ("Note on bass", "", ""),
            ("Basic sides north entry", "", ""),
            ("Set gain", "Bass Note", ""),
            ("Set gain", "", "Bass note"),
        ] {
            entry.label = label.into();
            entry.shortcut = shortcut.into();
            entry.detail = detail.into();
            let band = match_rank("bass note", &entry).unwrap().0;
            if let Some(higher) = previous {
                assert!(higher > band, "{higher:?} before {band:?}");
            }
            previous = Some(band);
        }
    }
}
