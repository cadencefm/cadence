//! Project and selection dependent commands. Opening a palette snapshots their
//! subjects and effective shortcuts before the overlay takes keyboard focus.
use super::CommandView;
use super::{catalog::commands, Insert, ShortcutIndex, StudioCommand as Op};
use crate::drafts::WorkflowKind;
use crate::{Detail, EntityRef, PinScope, Replacement, SongPropRow, TransportCommand};
use cadence_core::material::Node;
use cadence_core::mixer::RackRef;
use cadence_core::music::{key_prefers_flats, note_name_in_key, scale_label};
use cadence_core::params::ConductorSlotParam;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    App,
    Arrange,
    Audio,
    Author,
    Create,
    Edit,
    Effect,
    File,
    Fx,
    Lane,
    Layout,
    Lens,
    Live,
    Material,
    Midi,
    Mixer,
    Modulation,
    Rack,
    Section,
    Song,
    Sound,
    Theme,
    Transport,
    View,
}

impl Group {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::App => "APP",
            Self::Arrange => "ARRANGE",
            Self::Audio => "AUDIO",
            Self::Author => "AUTHOR",
            Self::Create => "CREATE",
            Self::Edit => "EDIT",
            Self::Effect => "EFFECT",
            Self::File => "FILE",
            Self::Fx => "FX",
            Self::Lane => "LANE",
            Self::Layout => "LAYOUT",
            Self::Lens => "LENS",
            Self::Live => "LIVE",
            Self::Material => "MATERIAL",
            Self::Midi => "MIDI",
            Self::Mixer => "MIXER",
            Self::Modulation => "MODULATION",
            Self::Rack => "RACK",
            Self::Section => "SECTION",
            Self::Song => "SONG",
            Self::Sound => "SOUND",
            Self::Theme => "THEME",
            Self::Transport => "TRANSPORT",
            Self::View => "VIEW",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub category: Group,
    pub label: String,
    pub detail: String,
    pub keywords: String,
    pub shortcut: String,
    command: Op,
}

impl Entry {
    pub(super) fn command(&self) -> Op {
        self.command
    }

    pub(super) fn priority(&self) -> i32 {
        // Prefer the preset browser over file management within a match band.
        const PRESET_BROWSER_PRIORITY: i32 = 12;
        match self.command {
            Op::BrowsePresets(_) => PRESET_BROWSER_PRIORITY,
            _ => 0,
        }
    }
}

pub(super) struct Catalog {
    shortcuts: ShortcutIndex,
    entries: Vec<Entry>,
}

impl Catalog {
    pub(super) fn entries(view: &CommandView<'_>) -> Vec<Entry> {
        let p = view.playback.document().project();
        let specs = commands(view);
        let mut catalog = Self {
            shortcuts: view.palette_shortcuts(),
            entries: Vec::with_capacity(
                specs.size_hint().0 + p.sections.len() + p.nodes.len() + p.racks.len(),
            ),
        };
        catalog.song(view);
        catalog.sound(view);
        for spec in specs {
            catalog.offer(
                spec.category,
                spec.title(),
                spec.detail,
                format!("{} {}", spec.id, spec.keywords),
                spec.op,
            );
        }
        catalog.transport(view);
        catalog.arrangement(view);
        catalog.effects(view);
        catalog.performance(view);
        catalog.properties(view);
        catalog.sections(view);
        catalog.material(view);
        catalog.racks(view);
        catalog.lanes(view);
        catalog.modulation(view);
        catalog.entries
    }

    fn offer(
        &mut self,
        category: Group,
        label: impl Into<String>,
        detail: impl Into<String>,
        keywords: impl Into<String>,
        command: Op,
    ) {
        self.entries.push(Entry {
            category,
            label: label.into(),
            detail: detail.into(),
            keywords: keywords.into(),
            shortcut: self.shortcuts.label(command),
            command,
        });
    }

    fn song(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        let song_root = note_name_in_key(p.root_midi, key_prefers_flats(p.root_midi, &p.scale));
        self.offer(
            Group::Song,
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
            Op::SONG_PROPERTIES,
        );
        self.offer(
            Group::Song,
            "Set Song Key & Scale",
            format!("Currently {} {}", song_root, scale_label(&p.scale)),
            "song key scale root major minor dorian phrygian lydian mixolydian blues chromatic",
            Op::SongProperties {
                row: SongPropRow::KeyRoot,
                edit: false,
            },
        );
        self.offer(
            Group::Song,
            "Set Tempo (BPM)",
            format!("Currently {:.1} BPM", p.bpm.as_f64()),
            "song tempo bpm speed",
            Op::SongProperties {
                row: SongPropRow::Tempo,
                edit: false,
            },
        );
        self.offer(
            Group::Song,
            "Set Song Length (Bars)",
            format!("Currently {} bars", p.bars.get()),
            "song length bars arrangement duration",
            Op::SongProperties {
                row: SongPropRow::Bars,
                edit: false,
            },
        );
        self.offer(
            Group::Song,
            "Rename Song",
            format!("Currently '{}'", p.title),
            "song title rename project",
            Op::SongProperties {
                row: SongPropRow::Title,
                edit: true,
            },
        );
    }

    fn sound(&mut self, view: &CommandView<'_>) {
        let voice_id = view
            .editor
            .workspace()
            .active_voice_rack(view.playback.document().project());
        let active_voice_label = voice_id
            .and_then(|id| view.playback.document().project().rack(id))
            .map(|r| {
                let voice = r.voice_patch();
                let zones = voice.map_or(0, |v| v.zones().len());
                let mods: usize =
                    voice.map_or(0, |v| v.zones().iter().map(|z| z.modules().len()).sum());
                format!("{} (Rack · {zones}z/{mods}m)", r.name)
            })
            .unwrap_or_else(|| "Active Voice Rack".into());
        let active_rack_target = match view.editor.workspace().detail() {
            Detail::Rack(r) => r,
            _ => view.editor.workspace().selection().rack(),
        };
        let active_rack_label =
            crate::workspace::mixer::label(view.playback.document().project(), active_rack_target);
        self.offer(
            Group::Sound,
            "Browse Rack Presets",
            format!("Live non-destructive preview on {active_voice_label}"),
            "preset browser presets patch sound instrument load",
            Op::BrowsePresets(voice_id),
        );
        self.offer(
            Group::Sound,
            "Save Rack Preset",
            format!("Save {active_voice_label} to disk"),
            "save preset export patch instrument json",
            Op::FileHub(crate::FileHubTarget::SavePreset),
        );
        self.offer(
            Group::Sound,
            "Rename Sound Rack",
            format!("Rename {active_rack_label}"),
            "rename rack instrument channel sound bus strip",
            Op::RenameEntity(EntityRef::Rack(active_rack_target)),
        );
        self.offer(
            Group::Sound,
            "Delete Sound Rack",
            format!("Delete {active_rack_label} (with dependency confirmation)"),
            "delete remove rack instrument channel bus sound",
            Op::DeleteEntity(EntityRef::Rack(active_rack_target)),
        );
    }

    fn transport(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        let playback = view.playback.playback_toggle();
        self.offer(
            Group::Transport,
            playback.title(),
            playback.detail(),
            "play pause transport start stop preview",
            Op::SetPlayback(playback),
        );
        let arm_take = !view.playback.takes().is_armed();
        self.offer(
            Group::Transport,
            if arm_take {
                "Arm Take Recording"
            } else {
                "Disarm Take Recording"
            },
            "Arm or disarm take recording on playback",
            "arm take disarm record performance",
            Op::Transport(TransportCommand::SetTakeArmed(arm_take)),
        );
        self.offer(
            Group::Transport,
            "Cycle Song End Rule",
            format!("Currently {:?}", p.end),
            "end rule loop stop continue",
            Op::Transport(TransportCommand::CycleEndRule),
        );
    }

    fn arrangement(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        if let Some(pid) = view.editor.workspace().selection().placement() {
            self.offer(
                Group::Author,
                "Replace Placement Node",
                "Swap the node played by the focused placement",
                "replace placement node pattern swap",
                Op::ReplacePlacement(pid, Replacement::Node),
            );
            self.offer(
                Group::Author,
                "Replace Placement Sound Rack",
                "Swap the Voice Rack played by the focused placement's lane",
                "replace placement rack instrument sound swap",
                Op::ReplacePlacement(pid, Replacement::Rack),
            );
            let ctx_desc = view
                .playback
                .document()
                .project()
                .placement(pid)
                .map(|(_, pl)| {
                    format!(
                        "Currently {}",
                        view.playback.document().format_context_mode(pl.context)
                    )
                })
                .unwrap_or_else(|| "Follow / Own / Instance".into());
            self.offer(
                Group::Arrange,
                "Set Placement Context",
                format!("{ctx_desc} · Follow, Own, or specific section instance"),
                "placement context follow own instance harmony key tempo feel",
                Op::SetPlacementContext(pid),
            );
        }
        let extract_target = view.editor.workspace().active_node_for_extract(p);
        let extract_target_name = extract_target
            .and_then(|id| view.playback.document().project().node(id))
            .map(Node::display_name);
        self.offer(
            Group::Author,
            "Extract Rhythm from Node",
            extract_target_name.as_deref().map_or_else(
                || "Extract a literal Rhythm node from the active Notes node".into(),
                |name| format!("Extract literal Rhythm hits from '{name}'"),
            ),
            "extract rhythm hits trigger node pattern notes derive separate",
            Op::ExtractRhythm(extract_target),
        );
        self.offer(
            Group::Author,
            "Extract Contour from Node",
            extract_target_name.as_deref().map_or_else(
                || "Extract a literal Degrees Values contour from the active Notes node".into(),
                |name| format!("Extract literal Degrees Values contour from '{name}'"),
            ),
            "extract contour degrees values melody pitch node pattern notes derive separate",
            Op::ExtractContour(extract_target),
        );
        let bar_map = p.bar_map();
        let silence_detail = view
            .editor
            .workspace()
            .selection()
            .lane()
            .and_then(|id| view.playback.document().project().lane(id))
            .map_or_else(
                || "Silence the focused Arrange lane over the highlighted block or section".into(),
                |lane| {
                    format!(
                        "Toggle silence on '{}' at bar {}",
                        lane.name,
                        bar_map
                            .bar_at_step(u64::from(view.editor.workspace().arrange().step))
                            .bar
                            + 1
                    )
                },
            );
        self.offer(
            Group::Arrange,
            "Silence Lane at Cursor",
            silence_detail,
            "silence lane mute gap block rest section override arrange",
            Op::SilenceLaneAtCursor,
        );
        let fold_detail = view
            .editor
            .workspace()
            .arrange()
            .shared_lanes(view.playback.document().project())
            .map(|(rack_id, lanes)| {
                let count = lanes.len();
                let name = view
                    .playback
                    .document()
                    .project()
                    .rack(rack_id)
                    .map_or("Rack", |r| r.name.as_str());
                if view
                    .editor
                    .workspace()
                    .arrange()
                    .folded_racks
                    .contains(&rack_id)
                {
                    format!("Unfold {name} ({count} shared lanes)")
                } else {
                    format!("Fold {count} lanes sharing {name} into one row")
                }
            })
            .unwrap_or_else(|| {
                "Collapse or expand Arrange lanes sharing the same Sound Rack".into()
            });
        self.offer(
            Group::Arrange,
            "Fold / Unfold Shared Rack Lanes",
            fold_detail,
            "fold unfold collapse expand shared rack instrument lanes arrange group",
            Op::ToggleFoldSharedLanes,
        );
        self.offer(
            Group::Section,
            "Set Section Tempo",
            view.playback
                .document()
                .placed_section_at(view.editor.workspace().arrange().step)
                .map_or_else(
                    || "Choose a section and override its tempo (BPM)".into(),
                    |placed| format!("Override tempo (BPM) on section '{}'", placed.name),
                ),
            "set section tempo bpm conductor speed override",
            Op::SetSectionConductor(
                view.playback
                    .document()
                    .placed_section_at(view.editor.workspace().arrange().step)
                    .map(|p| p.section),
                ConductorSlotParam::Tempo,
            ),
        );
        self.offer(
            Group::Section,
            "Set Section Feel",
            view.playback
                .document()
                .placed_section_at(view.editor.workspace().arrange().step)
                .map_or_else(
                    || "Choose a section and override its swing/feel amount".into(),
                    |placed| format!("Override feel/swing on section '{}'", placed.name),
                ),
            "set section feel swing groove conductor override",
            Op::SetSectionConductor(
                view.playback
                    .document()
                    .placed_section_at(view.editor.workspace().arrange().step)
                    .map(|p| p.section),
                ConductorSlotParam::Feel,
            ),
        );
    }

    fn effects(&mut self, view: &CommandView<'_>) {
        self.offer(
            Group::Mixer,
            "Add Effect (Choose Kind)",
            format!(
                "Add chain FX onto {}",
                crate::workspace::mixer::label(
                    view.playback.document().project(),
                    view.editor.workspace().selection().rack()
                )
            ),
            "add effect fx insert chain plugin",
            Op::Workflow(WorkflowKind::Effect),
        );
        let rack = view.editor.workspace().selection().rack();
        for Insert {
            kind, description, ..
        } in Insert::palette()
        {
            self.offer(
                Group::Fx,
                format!("Add Effect: {}", kind.label()),
                format!(
                    "Add on {} · {}",
                    crate::workspace::mixer::label(view.playback.document().project(), rack),
                    description
                ),
                format!("fx effect insert chain {}", kind.slug()),
                Op::AddEffect { rack, kind },
            );
        }
        self.offer(
            Group::Fx,
            "Browse Filter Grooves",
            format!(
                "Live non-destructive Filter groove picker ({} grooves loaded)",
                view.assets.filter_grooves().len()
            ),
            "filter groove browser picker pcf rhythmic envelope pattern",
            Op::BrowseFilterGrooves(
                view.editor
                    .active_filter_device(view.playback.document().project()),
            ),
        );
    }

    fn performance(&mut self, view: &CommandView<'_>) {
        let in_jam = view.editor.is_jam();
        self.offer(
            Group::Live,
            if in_jam {
                "Leave Jam Mode"
            } else {
                "Enter Jam Mode"
            },
            "Open or close the floating live performance keyboard & launch surface",
            "toggle jam live keyboard perform surface",
            if in_jam { Op::LeaveJam } else { Op::EnterJam },
        );
        self.offer(
            Group::Live,
            match view.playback.stage().changes() {
                None => "Stage Live Changes",
                Some([]) => "Exit Staging",
                Some(_) => "Review Staged Changes",
            },
            "Start synchronized multi-lane staging or open Stage finish prompt",
            "stage staging fire synchronized live launch",
            Op::ReviewStage,
        );
        let target = view
            .controls()
            .focused_param_address()
            .filter(|address| view.playback.performance().live_value(*address).is_some())
            .or_else(|| {
                view.playback
                    .performance()
                    .live_values()
                    .last()
                    .map(|(address, _)| *address)
            });
        let live_val_count = view.playback.performance().live_values().len();
        let focused_live_desc = target.map_or_else(
            || "Commit active live value as a curve breakpoint (or constant if undriven)".into(),
            |addr| {
                format!(
                    "Commit live value on {} (breakpoint default)",
                    view.parameters.param_label(addr)
                )
            },
        );
        self.offer(
            Group::Live,
            "Keep Live Value",
            focused_live_desc,
            "keep live value commit breakpoint ride automation parameter",
            Op::KeepLiveValue {
                target,
                flatten: false,
            },
        );
        self.offer(
            Group::Live,
            "Flatten Live Value to Constant",
            target.map_or_else(
                || "Write active live value directly as a constant parameter value".into(),
                |addr| {
                    format!(
                        "Flatten live value on {} to constant",
                        view.parameters.param_label(addr)
                    )
                },
            ),
            "flatten live value constant keep commit ride overwrite",
            Op::KeepLiveValue {
                target,
                flatten: true,
            },
        );
        self.offer(
            Group::Live,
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
            Op::KeepAllLiveValues { flatten: false },
        );
        self.offer(
            Group::Live,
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
            Op::KeepAllLiveValues { flatten: true },
        );
        self.offer(
            Group::Live,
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
            Op::ReleaseLiveValues,
        );
    }

    fn properties(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        self.offer(
            Group::View,
            "Cycle Top-Bar Stereo Meter",
            format!(
                "Currently {} · cycle Auto (Output hidden) / Always / Off",
                view.config.top_bar_meter.label()
            ),
            "cycle top bar stereo meter compact final chrome output hidden",
            Op::CycleTopBarMeter,
        );
        self.offer(
            Group::View,
            "Toggle Arrange Lane Meters",
            if view.config.show_arrange_lane_meters {
                "Currently visible · hide vertical per-lane meter pills in Arrange"
            } else {
                "Currently hidden · show vertical per-lane meter pills in Arrange"
            },
            "toggle arrange lane meters vertical gutter level monitoring",
            Op::ToggleArrangeLaneMeters,
        );
        let default_scale_lbl = cadence_core::music::named_scale(&view.config.default_scale)
            .map(|s| scale_label(&s))
            .unwrap_or("Natural Minor");
        self.offer(
            Group::App,
            "Default New-Project Scale",
            format!("Currently {default_scale_lbl} · edit in Settings"),
            "default scale new project settings key",
            Op::OpenDefaultScale,
        );
        if view
            .editor
            .workspace()
            .material_context(p)
            .can_edit_current_node_notes()
        {
            self.offer(
                Group::Author,
                "Set Note Sub-Step Offset",
                format!(
                    "Set exact micro-timing offset on step {} (e.g. 1/3, 1/2, 2/3, 3/4, 0.15)",
                    view.editor.workspace().pattern_state().position.step() + 1
                ),
                "substep offset micro timing flam triplet swing nudge fraction pattern note",
                Op::SetNoteSubStepOffset,
            );
        }
        self.offer(
            Group::Song,
            "Set Song Time Signature",
            format!(
                "Currently {} ({} steps/bar) · e.g. 4/4, 3/4, 6/8, 7/8, 5/4",
                p.time_signature.label(),
                p.time_signature.steps_per_bar()
            ),
            "time signature meter bars beats compound 3/4 4/4 5/4 6/8 7/8 9/8 12/8",
            Op::SetSongTimeSignature,
        );
    }

    fn sections(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        let bar_map = p.bar_map();
        let cursor = view.editor.workspace().arrange().step;
        let at_cursor = view
            .playback
            .document()
            .placed_section_at(view.editor.workspace().arrange().step);
        let here = bar_map.bar_at_step(u64::from(cursor)).bar + 1;
        let start_step = bar_map.snap_bar_down(u64::from(cursor)) as u32;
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
            self.offer(
                Group::Section,
                format!("Open Section: ~{}", sec.name),
                format!("Open Conductor Orbit & section inspector · {len_bars} bars · {placed}"),
                format!(
                    "open section inspect detail orbit ~{} {}",
                    sec.name, sec.name
                ),
                Op::OpenSection(sec.id),
            );
            self.offer(
                Group::Section,
                format!("Jump Section: {}", sec.name),
                format!("{len_bars} bars · {placed}"),
                format!("jump section goto {}", sec.name),
                Op::JumpSection(sec.id),
            );
            self.offer(
                Group::Section,
                format!("Loop Section: {}", sec.name),
                format!("Loop its next {len_bars} bars · {placed}"),
                format!("loop section repeat {}", sec.name),
                Op::LoopSection(sec.id),
            );
            let placed_here = at_cursor.as_ref().filter(|placed| placed.section == sec.id);
            if let Some(placed_here) = placed_here {
                let placed_bar = bar_map.bar_at_step(u64::from(placed_here.start_step)).bar + 1;
                self.offer(
                    Group::Section,
                    format!("Capture Into Section: {}", sec.name),
                    "Take what the song plays under it here; every instance plays it",
                    format!("capture section own take {}", sec.name),
                    Op::CaptureSection {
                        section: sec.id,
                        at_step: Some(cursor),
                    },
                );
                if let Some(block) = view
                    .at_cursor()
                    .filter(|b| matches!(b.home, cadence_core::material::Home::Section(_)))
                {
                    self.offer(
                        Group::Section,
                        format!("Make This Block This {}'s Own", sec.name),
                        "Edits then stay on this instance only; Revert to share with every instance",
                        format!("own vary override instance block {}", sec.name),
                        Op::OwnSectionBlock(block.id()),
                    );
                }
                if let Some(block) = view
                    .at_cursor()
                    .filter(|b| matches!(b.home, cadence_core::material::Home::Instance(_)))
                {
                    self.offer(
                        Group::Section,
                        format!("Revert This Block To Every {}", sec.name),
                        "Remove this instance's override so the section's shared block plays again",
                        format!("revert shared section block override {}", sec.name),
                        Op::RevertSectionBlock(block.id()),
                    );
                }
                self.offer(
                    Group::Section,
                    format!("Pin Parameter on Instance: {} @ bar {placed_bar}", sec.name),
                    "Pin any sound or score parameter override for this section instance only",
                    format!("pin value parameter override instance section {}", sec.name),
                    Op::PinValue(PinScope::Instance(placed_here.instance)),
                );
                self.offer(
                    Group::Section,
                    format!("Detach Section Here: {}", sec.name),
                    "These bars become the song's own placements again",
                    format!("detach section unfold edit {}", sec.name),
                    Op::DetachSection {
                        section: sec.id,
                        at_step: cursor,
                    },
                );
                self.offer(
                    Group::Section,
                    format!("Unplace Section Here: {}", sec.name),
                    format!(
                        "Remove this instance of {} from bar {placed_bar} (keeps the section definition)",
                        sec.name
                    ),
                    format!("unplace remove instance section {}", sec.name),
                    Op::UnplaceSection(placed_here.instance),
                );
            } else {
                self.offer(
                    Group::Section,
                    format!("Place Section Here: {}", sec.name),
                    format!("Another instance at bar {here} · {placed}"),
                    format!("place section instance repeat {}", sec.name),
                    Op::PlaceSection {
                        section: sec.id,
                        start_step,
                    },
                );
                self.offer(
                    Group::Section,
                    format!("Redefine Section From Here: {}", sec.name),
                    format!("It becomes what bar {here} onward plays, and is placed here"),
                    format!("capture redefine section from {}", sec.name),
                    Op::CaptureSection {
                        section: sec.id,
                        at_step: Some(start_step),
                    },
                );
            }
            self.offer(
                Group::Section,
                format!("Pin Parameter on Section: {}", sec.name),
                "Pin any sound or score parameter value across every instance of this section",
                format!("pin value parameter section conductor {}", sec.name),
                Op::PinValue(PinScope::Section(sec.id)),
            );
            self.offer(
                Group::Section,
                format!("Set Section Tempo: {}", sec.name),
                sec.conductor.tempo.map_or_else(
                    || format!("Currently inherited ({:.1} BPM)", p.bpm.as_f64()),
                    |t| format!("Currently {t:.1} BPM"),
                ),
                format!("set section tempo bpm {}", sec.name),
                Op::SetSectionConductor(Some(sec.id), ConductorSlotParam::Tempo),
            );
            self.offer(
                Group::Section,
                format!("Set Section Feel: {}", sec.name),
                sec.conductor.feel.map_or_else(
                    || "Currently inherited (song)".into(),
                    |f| format!("Currently {:.0}%", f * 100.0),
                ),
                format!("set section feel swing {}", sec.name),
                Op::SetSectionConductor(Some(sec.id), ConductorSlotParam::Feel),
            );
            self.offer(
                Group::Section,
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
                Op::SetSectionTimeSignature(sec.id),
            );
        }
    }

    fn material(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        let node_counts = p.pointer_counts();
        for node in p
            .nodes
            .iter()
            .filter(|n| crate::workspace::is_bank_material(n, &node_counts))
        {
            let name = node.display_name();
            let lbl = node.body.label();
            self.offer(
                Group::Material,
                format!("Open Material: {name}"),
                format!("{} · {}", lbl, node.body.summary()),
                format!("open pattern node material {name} {lbl}"),
                Op::OpenNode(node.id),
            );
        }
    }

    fn racks(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        for r_ref in crate::workspace::mixer::strips(p).map(|r| r.rack_ref()) {
            let rack_name =
                crate::workspace::mixer::label(view.playback.document().project(), r_ref)
                    .to_string();
            let detail = match r_ref {
                RackRef::Master => format!("Master Rack · {} FX", p.master.chain.len()),
                RackRef::Rack(rid) => view.playback.document().project().rack(rid).map_or_else(
                    || "Rack".into(),
                    |r| match r.voice_patch() {
                        Some(voice) => {
                            let zones = voice.zones().len();
                            let mods: usize = voice.zones().iter().map(|z| z.modules().len()).sum();
                            format!(
                                "Voice · {zones}z/{mods}m → {} · {} FX",
                                crate::workspace::mixer::label(
                                    view.playback.document().project(),
                                    r.out().output()
                                ),
                                r.chain.len()
                            )
                        }
                        None => format!(
                            "{} → {} · {} FX",
                            r.role().label(),
                            crate::workspace::mixer::label(
                                view.playback.document().project(),
                                r.out().output()
                            ),
                            r.chain.len()
                        ),
                    },
                ),
            };
            self.offer(
                Group::Rack,
                format!("Open Rack: {rack_name}"),
                detail,
                format!("open rack sound instrument channel bus return strip {rack_name}"),
                Op::OpenRack(r_ref),
            );
        }
        for (owner, dev) in p.all_effects_with_owner() {
            let rack_name =
                crate::workspace::mixer::label(view.playback.document().project(), owner);
            let state = if dev.bypassed { " · bypassed" } else { "" };
            self.offer(
                Group::Effect,
                format!("Open Effect: {}", dev.name),
                format!("{} on {rack_name}{state}", dev.kind.label()),
                format!(
                    "open effect fx insert chain {} {} {rack_name}",
                    dev.name,
                    dev.kind.label()
                ),
                Op::OpenEffect(dev.id),
            );
        }
    }

    fn lanes(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        for lane in &p.lanes {
            let placements = p.placements_on(lane);
            let rack_name = view
                .playback
                .document()
                .project()
                .rack(lane.rack)
                .map_or("?", |r| r.name.as_str());
            self.offer(
                Group::Lane,
                format!("Open Lane: {}", lane.name),
                format!(
                    "{rack_name} · {} placement{} · {} launch slot{}",
                    placements,
                    if placements == 1 { "" } else { "s" },
                    lane.launch.len(),
                    if lane.launch.len() == 1 { "" } else { "s" }
                ),
                format!("open lane track arrange {} {rack_name}", lane.name),
                Op::OpenLane(lane.id),
            );
            self.offer(
                Group::Lane,
                format!("Inspect Lane: {}", lane.name),
                format!("Open Lane Detail ({rack_name}, voice slots, launch slots)"),
                format!("inspect detail lane {} {rack_name}", lane.name),
                Op::InspectLane(lane.id),
            );
        }
    }

    fn modulation(&mut self, view: &CommandView<'_>) {
        let p = view.playback.document().project();
        for m in &p.modulations {
            let node = view.playback.document().node_name(m.node);
            let target = crate::links_ui::format_modulation_target(p, m.target);
            self.offer(
                Group::Modulation,
                format!("Open Modulation: {}", m.name),
                format!("{node} → {target}"),
                format!("open edit modulation automation {} {node} {target}", m.name),
                Op::Workflow(WorkflowKind::EditModulation(m.id)),
            );
        }
    }
}
