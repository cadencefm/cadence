//! Pickers: a list over the working deck that filters as you type after `/`,
//! chooses with a digit or Enter, and auditions with `A`.
use super::links_ui::LinkMenuAction;
use super::*;
use crate::layout::TileId;
use crate::preview_browser::{FilterListKeyOutcome, FilterPicker};
use crate::view::GraphCable;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::macros::{MacroControl, MAX_MACRO_BINDINGS};
use cadence_core::rack::{
    cable_default_amount, compile_zone_graph, format_cable_amount, InPort, ModuleKindTag,
    PatchCable,
};
use std::collections::HashSet;

/// Format the active quick-digit selection range for a picker with `count` visible items:
/// `None` when empty, `"1"` for 1 item, `"1–{n}"` for 2..=9 items, and `"1–9, 0"` for 10+ items.
pub(crate) fn quick_digit_range(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1".into()),
        2..=9 => Some(format!("1–{count}")),
        _ => Some("1–9, 0".into()),
    }
}

fn quick_digit_choose_hint(count: usize, separator: &str) -> String {
    let accept = crate::commands::dialog::DialogAction::Accept.label();
    match quick_digit_range(count) {
        Some(range) => format!("{range}{separator}{accept}"),
        None => accept,
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Purpose {
    Replace {
        placement: Id,
        what: Replacement,
    },
    ReplaceLaneRack {
        lane: Id,
    },
    PlacementContext {
        placement: Id,
        choices: Vec<ContextMode>,
    },
    PinValue {
        scope: PinScope,
        targets: Vec<ParamRef>,
    },
    SectionConductorSlot {
        slot: ConductorSlotParam,
    },
    BankAddLaunchable {
        lane: Id,
    },
    LaunchCycle,
    FilterEnvSource {
        device: Id,
    },
    GraphRouteRack {
        rack: Id,
    },
    GraphEditCable {
        cables: Vec<GraphCable>,
    },
    GraphDeleteCable {
        cables: Vec<GraphCable>,
    },
    Workflow {
        rack: Option<RackRef>,
        kinds: Vec<WorkflowKind>,
    },
    RackAddModule {
        rack: Id,
        zone_id: u16,
        kinds: Vec<ModuleKindTag>,
    },
    RackAddZone {
        rack: Id,
    },
    RackZonePreset {
        rack: Id,
        replace_active: bool,
        preset_ids: Vec<String>,
    },
    RackConnectCable {
        rack: Id,
        zone_id: u16,
        from_module: u16,
        targets: Vec<(u16, InPort)>,
    },
    RackRepatchCable {
        rack: Id,
        zone_id: u16,
        cable_id: u16,
        targets: Vec<(u16, InPort)>,
    },
    RackSelectCable {
        rack: Id,
        zone_id: u16,
    },
    MacroBindTarget {
        slot: u8,
        targets: Vec<ParamRef>,
    },
    LinkMenu {
        actions: Vec<LinkMenuAction>,
    },
    MidiPort {
        is_input: bool,
        ports: Vec<Option<String>>,
    },
    MidiProfile,
    MidiPadMode,
    MidiAddMapping {
        targets: Vec<(cadence_core::midi_map::MidiTarget, String)>,
    },
    AudioOutput {
        devices: Vec<Option<String>>,
    },
    AudioInput {
        devices: Vec<Option<String>>,
    },
    AudioSampleRate {
        rates: Vec<Option<u32>>,
    },
    AudioBufferSize {
        sizes: Vec<Option<u32>>,
    },
    SliceToKit {
        rack: Id,
        zone: u16,
        module: u16,
    },
    SampleEdit {
        target: cadence_core::rack::ModuleSampleKey,
        edits: Vec<SampleEditOp>,
    },
    MoveEffectToRack {
        device_id: Id,
    },
    PlaceExistingOnLane {
        lane: Id,
        start_step: u32,
    },
    MaterialAddStage {
        tile: TileId,
        bodies: Vec<(String, cadence_core::material::NodeBody)>,
    },
    MaterialSwapSideInput {
        tile: TileId,
        target_node: Id,
        side_index: usize,
    },
    MaterialJumpUse {
        targets: Vec<(Id, Id, u32)>,
    },
}

impl Purpose {
    fn cancel_message(&self) -> &'static str {
        match self {
            Self::LaunchCycle => "Launch quantize unchanged",
            Self::FilterEnvSource { .. } => "Env source unchanged",
            Self::GraphRouteRack { .. } => "Routing unchanged",
            Self::GraphEditCable { .. }
            | Self::GraphDeleteCable { .. }
            | Self::RackConnectCable { .. }
            | Self::RackRepatchCable { .. }
            | Self::RackSelectCable { .. } => "Cables unchanged",
            Self::RackAddModule { .. } => "No module added",
            Self::BankAddLaunchable { .. } => "No launchable added to lane",
            Self::PlacementContext { .. } => "Placement context unchanged",
            Self::PinValue { .. } => "No value pinned",
            Self::SectionConductorSlot { .. } => "Section conductor unchanged",
            Self::MacroBindTarget { .. } => "No binding added",
            Self::LinkMenu { .. } => "Links unchanged",
            Self::Workflow { .. } => "Nothing added",
            Self::MidiPort { .. } | Self::MidiProfile | Self::MidiPadMode => {
                "MIDI settings unchanged"
            }
            Self::MidiAddMapping { .. } => "No MIDI mapping added",
            Self::AudioOutput { .. }
            | Self::AudioInput { .. }
            | Self::AudioSampleRate { .. }
            | Self::AudioBufferSize { .. } => "Audio device settings unchanged",
            Self::RackAddZone { .. } | Self::RackZonePreset { .. } => "Zones unchanged",
            Self::SliceToKit { .. } => "Slice to Rack Kit cancelled",
            Self::SampleEdit { .. } => "Sample edit cancelled",
            Self::MoveEffectToRack { .. } => "Effect rack unchanged",
            Self::PlaceExistingOnLane { .. } => "Nothing placed",
            Self::MaterialAddStage { .. } => "No stage added",
            Self::MaterialSwapSideInput { .. } => "Side input unchanged",
            Self::MaterialJumpUse { .. } => "Stayed on current placement",
            Self::Replace { .. } | Self::ReplaceLaneRack { .. } => "Nothing replaced",
        }
    }
}

struct PickerAudition {
    node: Id,
    rack: Option<Id>,
}

#[derive(Clone, Debug)]
pub(crate) struct Picker {
    purpose: Purpose,
    title: String,
    /// Each choice carries a stable ID alongside its name and description.
    list: FilterPicker<(Id, String, String)>,
    current: Option<Id>,
}

/// What the UI shows for an open picker.
#[derive(Clone, Debug)]
pub struct PickerView {
    pub title: String,
    pub items: Vec<(String, String, bool)>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub filter: Option<String>,
    pub searching: bool,
    pub audition: bool,
}

fn audio_device_rows<'a>(
    devices: &'a [cadence_core::runtime::AudioDeviceInfo],
    active: Option<&'a str>,
) -> impl Iterator<Item = (Option<String>, String, String)> + 'a {
    devices.iter().map(move |device| {
        let mut tags = vec![format!("{} ch", device.channels)];
        if device.default_sample_rate > 0 {
            tags.push(crate::devices::format_sample_rate(
                device.default_sample_rate,
            ));
        }
        if device.is_default {
            tags.push("OS Default".into());
        }
        if active == Some(device.name.as_str()) {
            tags.push("Active".into());
        }
        (
            Some(device.name.clone()),
            device.name.clone(),
            tags.join(" · "),
        )
    })
}

impl Picker {
    /// Assign an ID once, before filtering, to keep each row paired with its payload.
    fn indexed<T: PartialEq>(
        title: impl Into<String>,
        rows: impl IntoIterator<Item = (T, String, String)>,
        selected: Option<&T>,
        purpose: impl FnOnce(Vec<T>) -> Purpose,
    ) -> Self {
        let (values, items): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .enumerate()
            .map(|(id, (value, label, detail))| (value, (id as Id, label, detail)))
            .unzip();
        let current =
            selected.map(|selected| values.iter().position(|v| v == selected).unwrap_or(0));
        Self {
            title: title.into(),
            purpose: purpose(values),
            list: FilterPicker::new(items, current.unwrap_or(0)),
            current: current.map(|index| index as Id),
        }
    }

    #[cfg(test)]
    pub(crate) fn purpose(&self) -> &Purpose {
        &self.purpose
    }

    fn matches(item: &(Id, String, String), query: &str) -> bool {
        query.is_empty() || matches_query(query, &item.1)
    }

    pub(crate) fn select_row(&mut self, row: usize) -> bool {
        let count = self.list.visible_count(Self::matches);
        self.list.select_row(row, count)
    }

    pub(crate) fn scroll(&mut self, delta: isize) {
        let count = self.list.visible_count(Self::matches);
        self.list.step_scroll(delta, count);
    }

    pub(crate) fn begin_search(&mut self) {
        self.list.begin_search();
    }

    pub(crate) fn searching(&self) -> bool {
        self.list.searching()
    }

    pub(crate) fn choose_hint(&self) -> String {
        quick_digit_choose_hint(self.list.visible_count(Self::matches), "/")
    }

    pub(crate) fn choice_status(&self) -> String {
        let count = self.list.visible_count(Self::matches);
        if self.searching() {
            return format!(
                "{} · {count} match{}",
                self.title,
                if count == 1 { "" } else { "es" }
            );
        }
        if count == 0 {
            return format!("{} · no matching choices", self.title);
        }
        let choices = quick_digit_choose_hint(count, " / ");
        format!("{} · {choices} choose", self.title)
    }

    pub(crate) fn query(&self) -> &str {
        &self.list.query
    }

    fn visible(&self) -> impl Iterator<Item = &(Id, String, String)> {
        let query = self.list.query.trim();
        self.list
            .entries
            .iter()
            .filter(move |item| Self::matches(item, query))
    }

    fn choice(&self, row: Option<usize>) -> Option<Id> {
        self.visible()
            .nth(row.unwrap_or(self.list.cursor))
            .map(|row| row.0)
    }
}

impl App {
    /// Items for a replace picker. Nodes are listed by their relation to `current`:
    /// the current one, then what derives from it, then what it is made of, then the rest.
    fn replace_picker_items(&self, what: Replacement, current: Id) -> Vec<(Id, String, String)> {
        match what {
            Replacement::Node => {
                let project = self.project();
                let counts = project.pointer_counts();
                let current_name = project
                    .node(current)
                    .map_or_else(String::new, Node::display_name);
                let mut ranked: Vec<(u8, (Id, String, String))> = project
                    .nodes
                    .iter()
                    .filter(|n| {
                        (crate::workspace::is_bank_material(n, &counts) || n.id == current)
                            && project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes)
                    })
                    .map(|n| {
                        let (rank, relation) = if n.id == current {
                            (0, String::new())
                        } else if project.derives_from(n.id, current) {
                            (1, format!(" · from {current_name}"))
                        } else if project.derives_from(current, n.id) {
                            (2, " · source".to_string())
                        } else {
                            (3, String::new())
                        };
                        let detail = format!("{}{relation}", n.body.summary());
                        (rank, (n.id, n.display_name(), detail))
                    })
                    .collect();
                ranked.sort_by_key(|(rank, _)| *rank);
                ranked.into_iter().map(|(_, item)| item).collect()
            }
            Replacement::Rack => self
                .project()
                .racks
                .iter()
                .filter_map(|r| {
                    let voice = r.voice_patch()?;
                    let zones = voice.zones.len();
                    let mods: usize = voice.zones.iter().map(|z| z.modules.len()).sum();
                    Some((r.id, r.name.clone(), format!("Rack · {zones}z/{mods}m")))
                })
                .collect(),
        }
    }

    pub(crate) fn open_replace(&mut self, placement: Id, what: Replacement) -> Result<Outcome> {
        let (lane, p) = self.placement(placement).context("Placement missing")?;
        let bar = self
            .project()
            .bar_map()
            .bar_at_step(p.start_step.max(0) as u64)
            .bar
            + 1;
        let (title, current) = match what {
            Replacement::Node => (format!("REPLACE NODE · {} · bar {bar}", lane.name), p.node),
            Replacement::Rack => (
                format!("REPLACE SOUND · {} · bar {bar}", lane.name),
                lane.rack,
            ),
        };
        let items = self.replace_picker_items(what, current);
        let cursor = items
            .iter()
            .position(|(id, _, _)| *id == current)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::Replace { placement, what },
            title,
            list: FilterPicker::new(items, cursor),
            current: Some(current),
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_replace_lane_rack(&mut self, lane_id: Id) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        let lane_name = lane.name.clone();
        let current = lane.rack;
        let items = self.replace_picker_items(Replacement::Rack, current);
        let cursor = items
            .iter()
            .position(|(id, _, _)| *id == current)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::ReplaceLaneRack { lane: lane_id },
            title: format!("REBIND SOUND · {lane_name}"),
            list: FilterPicker::new(items, cursor),
            current: Some(current),
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_placement_context_picker(&mut self, placement: Id) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let home = block.home;
        let (lane, p) = self.placement(placement).context("Placement missing")?;
        let lane_name = lane.name.clone();
        let current_mode = p.context;
        let rows = self.context_mode_candidates(home).into_iter().map(|mode| {
            let label = self.format_context_mode(mode);
            let detail = match mode {
                ContextMode::Follow => {
                    "Use harmony, key and feel at the current song position".into()
                }
                ContextMode::Own => {
                    "Use the owning section’s harmony, key and feel, including pickups".into()
                }
                ContextMode::Instance(_) => {
                    "Use this visit’s harmony, key and feel wherever the phrase plays".into()
                }
            };
            (mode, label, detail)
        });
        self.open_picker(Picker::indexed(
            format!("PLACEMENT CONTEXT · {lane_name}"),
            rows,
            Some(&current_mode),
            |choices| Purpose::PlacementContext { placement, choices },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_pin_value_picker(&mut self, scope: PinScope) -> Result<Outcome> {
        let project = self.project();
        let label = scope.label(project)?;
        let existing = scope.values(project)?;
        let all = self.all_bindable_macro_targets();
        ensure!(
            !all.is_empty(),
            "No parameters available to pin in this project yet"
        );
        let rows = all.into_iter().map(|(addr, name, cur)| {
            let detail = match existing.iter().find(|(a, _)| *a == addr) {
                Some((_, v)) => format!("{} · [pinned]", self.format_param(addr, *v)),
                None => cur,
            };
            (addr, name, detail)
        });
        self.open_picker(Picker::indexed(
            format!("PIN VALUE ON {} · {label}", scope.kind()),
            rows,
            None,
            |targets| Purpose::PinValue { scope, targets },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_section_conductor_slot_picker(
        &mut self,
        slot: ConductorSlotParam,
    ) -> Result<Outcome> {
        let sections = &self.project().sections;
        ensure!(
            !sections.is_empty(),
            "Create a section before setting section {}",
            slot.label().to_lowercase()
        );
        if sections.len() == 1 {
            return self.begin_param_value_input(
                ParamRef::Section {
                    section: sections[0].id,
                    slot,
                },
                String::new(),
            );
        }
        let items: Vec<(Id, String, String)> = sections
            .iter()
            .map(|sec| {
                let cur = match slot {
                    ConductorSlotParam::Tempo => sec.conductor.tempo.map_or_else(
                        || "Inherited (song)".into(),
                        |t| slot.format_native(t as f32),
                    ),
                    ConductorSlotParam::Feel => sec
                        .conductor
                        .feel
                        .map_or_else(|| "Inherited (song)".into(), |f| slot.format_native(f)),
                };
                (sec.id, sec.name.clone(), cur)
            })
            .collect();
        self.open_picker(Picker {
            purpose: Purpose::SectionConductorSlot { slot },
            title: format!("SET SECTION {}", slot.label().to_ascii_uppercase()),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_bank_add_launchable_picker(&mut self, lane: Id) -> Result<Outcome> {
        let lane_obj = self.lane(lane).context("Lane missing")?;
        ensure!(
            lane_obj.launch.len() < cadence_core::material::MAX_LANE_LAUNCHABLES,
            "Lane '{}' already has {} launchable slots",
            lane_obj.name,
            cadence_core::material::MAX_LANE_LAUNCHABLES
        );
        let lane_name = lane_obj.name.clone();
        let existing: HashSet<Id> = lane_obj.launch.iter().map(|e| e.node).collect();
        let project = self.project();
        let mut candidates: Vec<(bool, (Id, String, String))> = self
            .visible_nodes()
            .into_iter()
            .filter(|n| {
                !existing.contains(&n.id)
                    && project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes)
            })
            .map(|n| {
                let in_use = !project.consumers(n.id).is_empty();
                let detail = if in_use {
                    n.body.summary()
                } else {
                    format!("{} · unused", n.body.summary())
                };
                (in_use, (n.id, n.display_name(), detail))
            })
            .collect();
        candidates.sort_by_key(|(in_use, _)| *in_use);
        let mut items: Vec<(Id, String, String)> =
            candidates.into_iter().map(|(_, item)| item).collect();
        items.push((
            0,
            "[+] New Notes Pattern".into(),
            format!("Create a fresh 1-bar Notes pattern and add it to {lane_name}"),
        ));
        self.open_picker(Picker {
            purpose: Purpose::BankAddLaunchable { lane },
            title: format!("ADD LAUNCH SLOT · {lane_name}"),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_move_effect_rack_picker(&mut self, device_id: Id) -> Result<Outcome> {
        let (owner, dev) = self
            .project()
            .device(device_id)
            .context("Effect device missing")?;
        let dev_name = dev.name.clone();
        let mut items: Vec<(Id, String, String)> = self
            .project()
            .racks
            .iter()
            .map(|r| {
                let is_cur = owner == RackRef::Rack(r.id);
                let detail = if is_cur {
                    format!("{} · current ({} FX)", r.role().label(), r.chain.len())
                } else {
                    format!("{} · {} FX", r.role().label(), r.chain.len())
                };
                (r.id, r.name.clone(), detail)
            })
            .collect();
        let master_fx = self.project().master.chain.len();
        items.push((
            0,
            "Master".into(),
            if owner == RackRef::Master {
                format!("Master · current ({master_fx} FX)")
            } else {
                format!("Master · {master_fx} FX")
            },
        ));
        let current = match owner {
            RackRef::Master => Some(0),
            RackRef::Rack(rid) => Some(rid),
        };
        self.open_picker(Picker {
            purpose: Purpose::MoveEffectToRack { device_id },
            title: format!("MOVE EFFECT TO RACK · {dev_name}"),
            list: FilterPicker::new(items, 0),
            current,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_place_existing_on_lane_picker(
        &mut self,
        lane: Id,
        start_step: u32,
    ) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let project = self.project();
        let mut items: Vec<(Id, String, String)> = self
            .visible_nodes()
            .into_iter()
            .filter(|n| project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes))
            .map(|n| (n.id, n.display_name(), n.body.summary()))
            .collect();
        items.insert(
            0,
            (
                0,
                "[+] New Notes Pattern".into(),
                format!("Create a fresh Notes pattern and place on {lane_name}"),
            ),
        );
        self.open_picker(Picker {
            purpose: Purpose::PlaceExistingOnLane { lane, start_step },
            title: format!("PLACE MATERIAL ON {lane_name}"),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_material_add_stage_picker(
        &mut self,
        tile: TileId,
        anchor_node: Id,
    ) -> Result<Outcome> {
        use cadence_core::material::{ArpMode, NodeBody, NodeType, TransformOp, ValueUnit};

        self.layout()
            .deck(tile)
            .context("Material Rack closed")?
            .state
            .material
            .edit_scope
            .ensure_stage_editable()?;
        let project = self.project();
        let anchor = project.node(anchor_node).context("Material node missing")?;
        let anchor_name = anchor.display_name();
        let anchor_type = project.node_type(anchor_node)?;

        let first_of_type = |want: NodeType| -> Option<Id> {
            project
                .nodes
                .iter()
                .find(|n| {
                    !project.contains_material(n.id, anchor_node, None)
                        && project.node_type(n.id).ok() == Some(want)
                })
                .map(|n| n.id)
        };

        let mut rows = Vec::new();
        if anchor_type == NodeType::Notes {
            rows.push((
                "Variation",
                "Step-level delta overrides over base notes",
                NodeBody::Variation {
                    base: anchor_node,
                    changes: Vec::new(),
                },
            ));
        }
        let mut stage = |label: &'static str, detail: &'static str, op, side: Option<Id>| {
            rows.push((
                label,
                detail,
                NodeBody::Apply {
                    op,
                    main: anchor_node,
                    bypassed: false,
                    side: side.into_iter().collect(),
                },
            ));
        };
        const CHANCE: TransformOp = TransformOp::Chance {
            probability: 0.75,
            seed: 1,
        };
        match anchor_type {
            NodeType::Notes => {
                if let Some(id) = first_of_type(NodeType::Values(ValueUnit::Degrees)) {
                    stage(
                        "Follow",
                        "Move notes along a harmonic Degrees contour",
                        TransformOp::Follow,
                        Some(id),
                    );
                }
                stage(
                    "Arp Up ×2",
                    "Arpeggiate chords at double rate",
                    TransformOp::Arp {
                        mode: ArpMode::Up,
                        rate: 2,
                    },
                    None,
                );
                stage(
                    "Transpose +12st",
                    "Shift pitch up one octave",
                    TransformOp::Transpose { semitones: 12 },
                    None,
                );
                stage(
                    "Transpose -12st",
                    "Shift pitch down one octave",
                    TransformOp::Transpose { semitones: -12 },
                    None,
                );
                if let Some(id) = first_of_type(NodeType::Rhythm) {
                    stage(
                        "Mask",
                        "Gate notes using a Rhythm side input",
                        TransformOp::Mask,
                        Some(id),
                    );
                }
                if let Some(id) = first_of_type(NodeType::Values(ValueUnit::Normalized)) {
                    stage(
                        "Shape",
                        "Sculpt note velocity & gate from Values",
                        TransformOp::Shape,
                        Some(id),
                    );
                }
                stage(
                    "Range Fold",
                    "Fold pitches into C3..C5",
                    TransformOp::RangeFold {
                        low_midi: 48,
                        high_midi: 72,
                    },
                    None,
                );
                stage(
                    "Swing 18%",
                    "Delay off-beat 16ths for pocket groove",
                    TransformOp::Swing { amount: 0.18 },
                    None,
                );
                stage(
                    "Chance 75%",
                    "Deterministic probability gate per step",
                    CHANCE,
                    None,
                );
                stage(
                    "Ratchet ×2",
                    "Subdivide active hits into rapid retriggers",
                    TransformOp::Ratchet { count: 2 },
                    None,
                );
                stage(
                    "Velocity 85%",
                    "Scale dynamic intensity across all events",
                    TransformOp::Velocity { scale: 0.85 },
                    None,
                );
            }
            NodeType::Values(ValueUnit::Degrees) => {
                if let Some(id) = first_of_type(NodeType::Rhythm) {
                    stage(
                        "Notes From Values",
                        "Sample Degrees contour on a Rhythm pulse into Notes",
                        TransformOp::NotesFromValues {
                            degree_offset: 0,
                            velocity: Velocity::new(0.85)?,
                            gate: NoteGate::new(0.8)?,
                        },
                        Some(id),
                    );
                }
            }
            NodeType::Rhythm | NodeType::Values(ValueUnit::Normalized) => {}
        }

        stage(
            "Shift +1",
            "Rotate forward by 1 step",
            TransformOp::Shift { steps: 1 },
            None,
        );
        if anchor_type == NodeType::Rhythm {
            stage(
                "Chance 75%",
                "Deterministic probability gate per hit",
                CHANCE,
                None,
            );
        }
        stage(
            "Reverse",
            "Mirror backward across the period",
            TransformOp::Reverse,
            None,
        );
        stage(
            "Time Scale ×2",
            "Double-time playback speed",
            TransformOp::TimeScale { num: 2, den: 1 },
            None,
        );
        stage(
            "Time Scale ÷2",
            "Half-time playback speed",
            TransformOp::TimeScale { num: 1, den: 2 },
            None,
        );
        if anchor_type == NodeType::Notes {
            if let Some(id) = first_of_type(NodeType::Notes) {
                stage(
                    "Every 2",
                    "Alternate every 2nd cycle with another Notes node",
                    TransformOp::Every { interval: 2 },
                    Some(id),
                );
                stage(
                    "Stack",
                    "Layer another Notes stream polyphonically",
                    TransformOp::Stack,
                    Some(id),
                );
                stage(
                    "Concat",
                    "Play sequentially followed by another Notes node",
                    TransformOp::Concat,
                    Some(id),
                );
            }
        }
        let choices = rows.into_iter().map(|(suffix, detail, body)| {
            (
                (format!("{anchor_name} · {suffix}"), body),
                suffix.into(),
                detail.into(),
            )
        });
        self.open_picker(Picker::indexed(
            format!("ADD STAGE AFTER {anchor_name}"),
            choices,
            None,
            |bodies| Purpose::MaterialAddStage { tile, bodies },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_material_side_input_picker(
        &mut self,
        tile: TileId,
        target_node: Id,
        side_index: usize,
    ) -> Result<Outcome> {
        self.layout()
            .deck(tile)
            .context("Material Rack closed")?
            .state
            .material
            .edit_scope
            .ensure_stage_editable()?;
        let project = self.project();
        let target = project.node(target_node).context("Stage node missing")?;
        let roles = target.body.source_roles();
        let (current_side_id, role_label) = roles
            .get(side_index + 1)
            .copied()
            .context("Side input slot missing")?;
        let want_type = project.node_type(current_side_id)?;

        let items: Vec<(Id, String, String)> = project
            .nodes
            .iter()
            .filter(|n| {
                !project.contains_material(n.id, target_node, None)
                    && project.node_type(n.id).ok() == Some(want_type)
            })
            .map(|n| {
                (
                    n.id,
                    n.display_name(),
                    format!("{} · {} stp", n.body.summary(), self.node_period(n.id)),
                )
            })
            .collect();
        ensure!(!items.is_empty(), "No compatible nodes available");
        self.open_picker(Picker {
            purpose: Purpose::MaterialSwapSideInput {
                tile,
                target_node,
                side_index,
            },
            title: format!("SWAP {role_label} ON {}", target.display_name()),
            list: FilterPicker::new(items, 0),
            current: Some(current_side_id),
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_material_uses_picker(&mut self, node_id: Id) -> Result<Outcome> {
        let project = self.project();
        let node_name = project
            .node(node_id)
            .map_or_else(|| "Material".into(), Node::display_name);
        let mut rows = Vec::new();
        let bar_map = project.bar_map();

        for at in self.material_uses(node_id) {
            let Some(block) = project.block(at.placement, at.visit) else {
                continue;
            };
            let Some(pl) = block.as_play() else { continue };
            let lane_name = project.lane(at.lane).map_or("Lane", |l| l.name.as_str());
            let name = project
                .node(pl.node)
                .map_or_else(|| "Material".into(), Node::display_name);
            let (bar, beat, _) = bar_map.step_to_bar_beat_step(u64::from(at.song_step));
            let section = block
                .home
                .instance()
                .and_then(|v| project.section(v.section))
                .map(|sec| format!("{} · ", sec.name))
                .unwrap_or_default();
            rows.push((
                (at.lane, at.placement, at.song_step),
                format!("{lane_name} · {name}"),
                format!("{section}Bar {bar}.{beat} · {} stp", pl.length_steps),
            ));
        }
        if rows.is_empty() {
            self.set_status(format!("'{node_name}' is not placed on Score yet"));
            return Ok(Outcome::default());
        }
        self.open_picker(Picker::indexed(
            format!("USES OF {node_name}"),
            rows,
            None,
            |targets| Purpose::MaterialJumpUse { targets },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_cycle_boundary_picker(&mut self) -> Result<Outcome> {
        let items: Vec<(Id, String, String)> = self
            .visible_nodes()
            .into_iter()
            .map(|n| {
                (
                    n.id,
                    n.display_name(),
                    format!("{} · {} steps", n.body.summary(), self.node_period(n.id)),
                )
            })
            .collect();
        ensure!(
            !items.is_empty(),
            "Create a node before selecting a Cycle launch boundary"
        );
        let current = match self.project().timing.launch {
            cadence_core::material::Boundary::Cycle { node } => Some(node),
            _ => None,
        };
        let cursor = current
            .and_then(|cid| items.iter().position(|(id, _, _)| *id == cid))
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::LaunchCycle,
            title: "LAUNCH QUANTIZE · CYCLE NODE".into(),
            list: FilterPicker::new(items, cursor),
            current,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_filter_env_source_picker(&mut self, device: Id) -> Result<Outcome> {
        let (_, dev) = self.effect(device).context("Effect missing")?;
        let current_node = match dev.kind {
            cadence_core::mixer::EffectKind::Filter(fp) => fp.env_node_id,
            _ => bail!("Only Filter effects support a rhythmic envelope source"),
        };
        let dev_name = dev.name.clone();
        let bank_count = self.filter_grooves().len();
        let bank_desc = if bank_count == 0 {
            "Built-in bank (empty · neutral pulse)".into()
        } else {
            format!(
                "Built-in bank ({bank_count} groove{})",
                if bank_count == 1 { "" } else { "s" }
            )
        };
        let mut items: Vec<(Id, String, String)> = vec![(0, "Groove Bank".into(), bank_desc)];
        for nid in self.filter_env_node_candidates() {
            if let Some(node) = self.node(nid) {
                let period = self.node_period(nid);
                let detail = if period > 64 {
                    format!("{} · {period} steps (64-step window)", node.body.summary())
                } else {
                    format!("{} · {period} steps", node.body.summary())
                };
                items.push((nid, node.display_name(), detail));
            }
        }
        let current = Some(current_node.unwrap_or(0));
        let cursor = current
            .and_then(|cid| items.iter().position(|(id, _, _)| *id == cid))
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::FilterEnvSource { device },
            title: format!("FILTER ENV SOURCE · {dev_name}"),
            list: FilterPicker::new(items, cursor),
            current,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_graph_route_rack_picker(&mut self, rack: Id) -> Result<Outcome> {
        let r = self.rack(rack).context("Rack missing")?;
        ensure!(
            r.role() != RackRole::Return,
            "Return racks always route directly to Master"
        );
        let rack_name = r.name.clone();
        let current_out = r.out.output;
        let targets = cadence_core::mixer::valid_output_targets(&self.project().racks, rack);
        let items: Vec<(Id, String, String)> = targets
            .into_iter()
            .map(|dest| match dest {
                RackRef::Master => (0, "Master".into(), "Master output rack".into()),
                RackRef::Rack(gid) => {
                    let gname = self.rack_name(RackRef::Rack(gid)).to_string();
                    let next = self.rack(gid).map_or("Master".into(), |g| {
                        self.rack_name(g.out.output).to_string()
                    });
                    (gid, gname, format!("Bus rack → {next}"))
                }
            })
            .collect();
        let current_id = match current_out {
            RackRef::Master => 0,
            RackRef::Rack(id) => id,
        };
        let cursor = items
            .iter()
            .position(|(id, _, _)| *id == current_id)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::GraphRouteRack { rack },
            title: format!("ROUTE OUTPUT · {rack_name}"),
            list: FilterPicker::new(items, cursor),
            current: Some(current_id),
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_graph_cable_picker(
        &mut self,
        title: String,
        entries: Vec<(GraphCable, String, String)>,
        delete: bool,
    ) -> Result<Outcome> {
        self.open_picker(Picker::indexed(title, entries, None, |cables| {
            if delete {
                Purpose::GraphDeleteCable { cables }
            } else {
                Purpose::GraphEditCable { cables }
            }
        }));
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_add_module_picker(&mut self, rack: Id) -> Result<Outcome> {
        let voice = self.voice_patch(rack).context("Voice Rack missing")?;
        let z_idx = voice.clamp_zone_index(self.rack_ui_for(rack).zone_cursor);
        let zone = voice.zones.get(z_idx).context("Rack zone missing")?;
        ensure!(
            zone.modules.len() < cadence_core::rack::MAX_MODULES_PER_ZONE,
            "Zone '{}' already has the maximum {} modules",
            zone.name,
            cadence_core::rack::MAX_MODULES_PER_ZONE
        );
        let zone_id = zone.id;
        let zone_name = zone.name.clone();
        let kinds = ModuleKindTag::ADDABLE.to_vec();
        let items: Vec<(Id, String, String)> = kinds
            .iter()
            .enumerate()
            .map(|(i, &tag)| {
                let desc = match tag {
                    ModuleKindTag::Vco => "Oscillator · Sine/Tri/Saw/Pulse · FM & PW",
                    ModuleKindTag::Sampler => "Sample player · WAV loop/slice/pitch",
                    ModuleKindTag::Noise => "Noise source · White/Pink",
                    ModuleKindTag::Env => "ADSR / Hold-Decay envelope (CV modulator)",
                    ModuleKindTag::Lfo => "Low-frequency oscillator (free/sync CV)",
                    ModuleKindTag::Filter => "SVF/Acid/6dB filter · Cutoff/Res/CV",
                    ModuleKindTag::Vca => "Voltage-controlled amplifier / RingMod",
                    ModuleKindTag::Drive => "Waveshaper saturation & overdrive",
                    ModuleKindTag::LoFi => "Bitcrusher & sample-rate reducer",
                    ModuleKindTag::Resonator => {
                        "Modal physical resonator · String/Bar/Membrane/Plate"
                    }
                    ModuleKindTag::Out => "Voice output stage",
                };
                (i as Id, tag.label().to_string(), desc.to_string())
            })
            .collect();
        self.open_picker(Picker {
            purpose: Purpose::RackAddModule {
                rack,
                zone_id,
                kinds,
            },
            title: format!("ADD MODULE · {zone_name}"),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_add_zone_picker(&mut self, rack: Id) -> Result<Outcome> {
        let r = self.rack(rack).context("Rack missing")?;
        let voice = r.voice_patch().context("Rack has no voice stage")?;
        let rack_name = r.name.clone();
        let active_zone = voice
            .zones
            .get(self.active_zone_index(rack, voice))
            .map(|z| z.name.clone())
            .unwrap_or_else(|| "Zone".into());
        let items = vec![
            (
                0,
                "Blank Sampler".into(),
                "New [Sampler → Out] zone ready for sample load".into(),
            ),
            (
                1,
                "Synth Pad".into(),
                "New fixed-pitch Synth drum/percussion voice on next free key".into(),
            ),
            (
                2,
                "Blank Modular".into(),
                "Clean Eurorack canvas (Out module ready to patch)".into(),
            ),
            (
                3,
                "Sample Browser…".into(),
                "Browse audio files and add a new sample-loaded zone".into(),
            ),
            (
                4,
                "From Preset (New Zone)…".into(),
                "Append any single-zone Rack preset as a new zone".into(),
            ),
            (
                5,
                format!("Load Preset into '{active_zone}'…"),
                "Replace the active zone's voice from a single-zone preset".into(),
            ),
            (
                6,
                "Import Sample Folder…".into(),
                "Scan a folder of audio files into key-mapped kit zones".into(),
            ),
            (
                7,
                "Blank Synth Kit".into(),
                "Seed pure-synthesis starter drum pads (BD, SD, CH, OH with hat choke group)"
                    .into(),
            ),
        ];
        self.open_picker(Picker {
            purpose: Purpose::RackAddZone { rack },
            title: format!("ADD ZONE · {rack_name}"),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_zone_preset_picker(
        &mut self,
        rack: Id,
        replace_active: bool,
    ) -> Result<Outcome> {
        let r = self.rack(rack).context("Rack missing")?;
        let voice = r.voice_patch().context("Rack has no voice stage")?;
        let title = if replace_active {
            let zname = voice
                .zones
                .get(self.active_zone_index(rack, voice))
                .map_or("Zone", |z| z.name.as_str());
            format!("LOAD PRESET INTO ZONE · {zname}")
        } else {
            format!("ADD ZONE FROM PRESET · {}", r.name)
        };
        let mut entries: Vec<(String, String, String)> = self
            .presets()
            .entries()
            .iter()
            .filter(|e| e.patch.zones.len() == 1)
            .map(|e| {
                let cat = e.category.as_deref().unwrap_or("Rack");
                let z0 = &e.patch.zones[0];
                (
                    e.id.clone(),
                    e.name.clone(),
                    format!("{cat} · {}m/{}c", z0.modules.len(), z0.cables.len()),
                )
            })
            .collect();
        entries.sort_by_key(|a| a.1.to_ascii_lowercase());
        ensure!(
            !entries.is_empty(),
            "No single-zone presets available in preset catalog"
        );
        self.open_picker(Picker::indexed(title, entries, None, |preset_ids| {
            Purpose::RackZonePreset {
                rack,
                replace_active,
                preset_ids,
            }
        }));
        Ok(Outcome::default())
    }

    #[allow(clippy::type_complexity)]
    fn rack_cable_target_candidates(
        zone: &cadence_core::rack::RackZone,
        from_module: u16,
        src_tag: ModuleKindTag,
        existing_cable: Option<PatchCable>,
    ) -> (Vec<(u16, InPort)>, Vec<(Id, String, String)>, Option<Id>) {
        let mut candidates: Vec<(u8, u16, InPort, String, String, bool)> = Vec::new();
        for dst in &zone.modules {
            let dst_tag = dst.kind.tag();
            for &port in dst_tag.in_ports() {
                let is_current =
                    existing_cable.is_some_and(|c| dst.id == c.to_module && port == c.to_port);
                let dup = zone.cables.iter().any(|c| {
                    existing_cable.is_none_or(|ec| c.id != ec.id)
                        && c.from_module == from_module
                        && c.to_module == dst.id
                        && c.to_port == port
                });
                if dup {
                    continue;
                }
                let default_amt = cable_default_amount(dst_tag, port);
                let mut probe = zone.clone();
                let probe_id = if let Some(ec) = existing_cable {
                    if let Some(c) = probe.cable_mut(ec.id) {
                        c.to_module = dst.id;
                        c.to_port = port;
                    }
                    ec.id
                } else {
                    let cid = probe.next_cable_id();
                    probe
                        .cables
                        .push(PatchCable::new(cid, from_module, dst.id, port, default_amt));
                    cid
                };
                let is_feedback = compile_zone_graph(&probe)
                    .ok()
                    .and_then(|g| {
                        g.cables
                            .iter()
                            .find(|c| c.cable_id == probe_id)
                            .map(|c| c.feedback)
                    })
                    .unwrap_or(false);
                let is_default = dst_tag.default_in_port(src_tag) == Some(port);
                let rank = if is_current {
                    0
                } else if dst.id == from_module {
                    4
                } else if is_feedback {
                    3
                } else if is_default {
                    1
                } else {
                    2
                };
                let mut detail = format!(
                    "{} · default {}",
                    port.label(),
                    format_cable_amount(dst_tag, port, default_amt)
                );
                if is_current {
                    detail.push_str(" (current)");
                } else if is_feedback {
                    detail.push_str(" [z-1]");
                } else if existing_cable.is_none() && is_default {
                    detail.push_str(" *");
                }
                candidates.push((
                    rank,
                    dst.id,
                    port,
                    format!("{}.{}", dst.name, port.short_label()),
                    detail,
                    is_current,
                ));
            }
        }
        candidates.sort_by_key(|(rank, _, _, _, _, _)| *rank);
        let mut targets = Vec::with_capacity(candidates.len());
        let mut items = Vec::with_capacity(candidates.len());
        let mut current = None;
        for (idx, (_, dst_id, port, name, detail, is_cur)) in candidates.into_iter().enumerate() {
            if is_cur {
                current = Some(idx as Id);
            }
            targets.push((dst_id, port));
            items.push((idx as Id, name, detail));
        }
        (targets, items, current)
    }

    pub(crate) fn open_rack_repatch_cable_picker(
        &mut self,
        rack: Id,
        zone_id: u16,
        cable_id: u16,
    ) -> Result<Outcome> {
        let voice = self.voice_patch(rack).context("Voice Rack missing")?;
        let zone = voice.zone(zone_id).context("Rack zone missing")?;
        let cable = *zone.cable(cable_id).context("Patchbay cable missing")?;
        let src = zone
            .module(cable.from_module)
            .context("Source module missing")?;
        let src_name = src.name.clone();
        let (targets, items, current) = Self::rack_cable_target_candidates(
            zone,
            cable.from_module,
            src.kind.tag(),
            Some(cable),
        );
        ensure!(
            !items.is_empty(),
            "No valid destination ports available to re-patch c{cable_id}"
        );
        self.open_picker(Picker {
            purpose: Purpose::RackRepatchCable {
                rack,
                zone_id,
                cable_id,
                targets,
            },
            title: format!("RE-PATCH c{cable_id} FROM {src_name} → TARGET.PORT"),
            list: FilterPicker::new(items, 0),
            current,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_connect_cable_picker(
        &mut self,
        rack: Id,
        zone_id: u16,
        from_module: u16,
    ) -> Result<Outcome> {
        let voice = self.voice_patch(rack).context("Voice Rack missing")?;
        let zone = voice.zone(zone_id).context("Rack zone missing")?;
        let src = zone.module(from_module).context("Source module missing")?;
        ensure!(
            src.kind.has_output(),
            "Module '{}' ({}) has no output jack",
            src.name,
            src.kind.tag().label()
        );
        ensure!(
            zone.cables.len() < cadence_core::rack::MAX_CABLES_PER_ZONE,
            "Zone '{}' already has the maximum {} cables",
            zone.name,
            cadence_core::rack::MAX_CABLES_PER_ZONE
        );
        let src_name = src.name.clone();
        let zone_name = zone.name.clone();
        let (targets, items, _) =
            Self::rack_cable_target_candidates(zone, from_module, src.kind.tag(), None);
        ensure!(
            !items.is_empty(),
            "No valid input ports available in zone '{zone_name}'"
        );
        self.open_picker(Picker {
            purpose: Purpose::RackConnectCable {
                rack,
                zone_id,
                from_module,
                targets,
            },
            title: format!("PATCH FROM {src_name} → TARGET.PORT"),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_select_cable_picker(
        &mut self,
        rack: Id,
        zone_id: u16,
        attached: &[u16],
    ) -> Result<Outcome> {
        let voice = self.voice_patch(rack).context("Voice Rack missing")?;
        let zone = voice.zone(zone_id).context("Rack zone missing")?;
        let compiled = compile_zone_graph(zone).ok();
        let mut items = Vec::new();
        for &cid in attached {
            let Some(cable) = zone.cable(cid) else {
                continue;
            };
            let src_name = zone
                .module(cable.from_module)
                .map_or("?", |m| m.name.as_str());
            let (dst_name, dst_tag) = zone
                .module(cable.to_module)
                .map_or(("?", ModuleKindTag::Out), |m| {
                    (m.name.as_str(), m.kind.tag())
                });
            let is_fb = compiled
                .as_ref()
                .and_then(|g| g.cables.iter().find(|c| c.cable_id == cid))
                .is_some_and(|c| c.feedback);
            let mut detail = format_cable_amount(dst_tag, cable.to_port, cable.amount);
            if is_fb {
                detail.push_str(" [z-1]");
            }
            items.push((
                Id::from(cid),
                format!(
                    "#{cid} {src_name} → {dst_name}.{}",
                    cable.to_port.short_label()
                ),
                detail,
            ));
        }
        ensure!(!items.is_empty(), "No attached cables found");
        self.open_picker(Picker {
            purpose: Purpose::RackSelectCable { rack, zone_id },
            title: "EDIT PATCH CABLE AMOUNT".into(),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_macro_bind_picker(&mut self, slot: u8) -> Result<Outcome> {
        let existing_bindings: Vec<ParamRef> = self
            .project()
            .macro_control(slot)
            .map(|m| m.bindings.iter().map(|b| b.target).collect())
            .unwrap_or_default();
        ensure!(
            existing_bindings.len() < MAX_MACRO_BINDINGS,
            "Macro M{} already has the maximum {MAX_MACRO_BINDINGS} bindings",
            usize::from(slot) + 1
        );
        let all = self.all_bindable_macro_targets();
        ensure!(
            !all.is_empty(),
            "No bindable parameters exist in this project yet"
        );
        let mname = self
            .project()
            .macro_control(slot)
            .map_or_else(|| MacroControl::default_name(slot), |m| m.name.clone());
        let rows = all.into_iter().map(|(addr, name, cur)| {
            let detail = if existing_bindings.contains(&addr) {
                format!("{cur} · [bound]")
            } else {
                cur
            };
            (addr, name, detail)
        });
        self.editor
            .workspace
            .focus_macro(self.playback.project(), usize::from(slot), None);
        self.open_picker(Picker::indexed(
            format!("BIND TARGET → M{} {mname}", usize::from(slot) + 1),
            rows,
            None,
            |targets| Purpose::MacroBindTarget { slot, targets },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_link_menu_picker(
        &mut self,
        title: String,
        entries: Vec<(LinkMenuAction, String, String)>,
    ) -> Result<Outcome> {
        let mut actions = Vec::with_capacity(entries.len());
        let mut items = Vec::with_capacity(entries.len());
        for (idx, (action, name, detail)) in entries.into_iter().enumerate() {
            actions.push(action);
            items.push((idx as Id, name, detail));
        }
        self.open_picker(Picker {
            purpose: Purpose::LinkMenu { actions },
            title,
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_graph_add_picker(&mut self) -> Result<Outcome> {
        let rows = [
            (
                WorkflowKind::Send,
                "Add Rack Send…".into(),
                "Route a Voice or Bus Rack to a Return Rack".into(),
            ),
            (
                WorkflowKind::Modulation,
                "Add Modulation…".into(),
                "Connect a Values curve to any Rack, Effect, Out, Macro, or Score target".into(),
            ),
            (
                WorkflowKind::Duck,
                "Add Sidechain Duck…".into(),
                "Trigger gain ducking on a Rack from a Lane".into(),
            ),
        ];
        self.open_picker(Picker::indexed(
            "ADD GRAPH CONNECTION",
            rows,
            None,
            |kinds| Purpose::Workflow { rack: None, kinds },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_mixer_add_picker(&mut self, rack: RackRef) -> Result<Outcome> {
        let name = self.rack_name(rack);
        let mut rows = vec![(
            WorkflowKind::Effect,
            "Add Chain Effect…".into(),
            format!("Add EQ, Filter, Comp, Drive, Delay, Chorus, Reverb, or Limiter on {name}"),
        )];
        if self.rack_ref(rack).is_some_and(|r| r.role().can_send()) {
            rows.push((
                WorkflowKind::Send,
                "Add Rack Send…".into(),
                format!("Route {name} to a Return Rack"),
            ));
        }
        rows.push((
            WorkflowKind::Duck,
            "Add Sidechain Duck…".into(),
            format!("Configure lane-triggered ducking on {name}"),
        ));
        rows.push((
            WorkflowKind::BusRack,
            "Add Bus / Return Rack…".into(),
            "Create a new Bus or Return Sound Rack".into(),
        ));
        self.open_picker(Picker::indexed(
            format!("ADD TO MIXER · {name}"),
            rows,
            None,
            |kinds| Purpose::Workflow {
                rack: Some(rack),
                kinds,
            },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_midi_port_picker(&mut self, is_input: bool) -> Result<Outcome> {
        let midi = self.midi();
        let (available, connected, title, off) = if is_input {
            (
                midi.input_ports(),
                midi.input_port(),
                "MIDI INPUT PORT",
                "Disable MIDI input device",
            )
        } else {
            (
                midi.output_ports(),
                midi.output_port(),
                "MIDI OUTPUT PORT",
                "Disable MIDI output LED/OLED feedback",
            )
        };
        let rows = std::iter::once((None, "Off (Disconnected)".into(), off.into())).chain(
            available.iter().map(|name| {
                let detail = if connected == Some(name.as_str()) {
                    "Connected"
                } else {
                    "Available OS MIDI port"
                };
                (Some(name.clone()), name.clone(), detail.into())
            }),
        );
        self.open_picker(Picker::indexed(
            title,
            rows,
            Some(&connected.map(str::to_owned)),
            |ports| Purpose::MidiPort { is_input, ports },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_midi_profile_picker(&mut self) -> Result<Outcome> {
        use cadence_core::midi_map::MidiProfile;
        let mut items: Vec<(Id, String, String)> = MidiProfile::BUILTIN_IDS
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let prof = MidiProfile::by_id(id);
                (
                    i as Id,
                    prof.name,
                    format!(
                        "{} bindings · feedback: {}",
                        prof.mappings.len(),
                        prof.feedback.label()
                    ),
                )
            })
            .collect();
        items.push((
            100,
            "Load Custom Profile (.midi.json)…".into(),
            "Browse or import a custom controller profile JSON via File Hub".into(),
        ));
        items.push((
            101,
            "Save Active Profile (.midi.json)…".into(),
            "Export active profile and user MIDI Learn mappings via File Hub".into(),
        ));
        let current = if self.midi().custom_profile().is_some() {
            None
        } else {
            MidiProfile::BUILTIN_IDS
                .iter()
                .position(|&id| id == self.config().midi_profile)
                .map(|i| i as Id)
        };
        let cursor = current.unwrap_or(0) as usize;
        self.open_picker(Picker {
            purpose: Purpose::MidiProfile,
            title: "MIDI CONTROLLER PROFILE".into(),
            list: FilterPicker::new(items, cursor),
            current,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_slice_to_kit_picker(
        &mut self,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(rack, zone, module)
            .context("Sampler module missing")?;
        let sample = self
            .loaded_sample_for(rack, zone, module)
            .context("Load a sample before slicing to a Rack kit")?;
        let pad_count = smp.kit_markers(sample.frames)?.count();
        let items = vec![
            (
                0,
                format!("New Rack Kit + Slice Notes Node ({pad_count} pads)"),
                "Creates a new chromatic Voice Rack Kit (C2+), sequential Notes node & Arrange Placement".into(),
            ),
            (
                1,
                format!("New Rack Kit Only ({pad_count} pads)"),
                "Creates a new chromatic Voice Rack Kit (C2+) with choke group 1".into(),
            ),
            (
                2,
                format!("Replace Current Rack with Sliced Kit ({pad_count} pads)"),
                "Replaces this Rack's voice zones with the sliced kit (single undoable step)".into(),
            ),
        ];
        self.open_picker(Picker {
            purpose: Purpose::SliceToKit { rack, zone, module },
            title: format!("SLICE TO RACK KIT · {} ({pad_count} pads)", sample.name),
            list: FilterPicker::new(items, 0),
            current: Some(0),
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_sample_edit_picker(
        &mut self,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let smp = self
            .sampler_module_at(rack, zone, module)
            .context("Sampler module missing")?;
        let sample = self
            .loaded_sample_for(rack, zone, module)
            .with_context(|| self.sample_required())?;
        let total = sample.frames;
        let sr = sample.sample_rate.max(8_000);
        let (crop_start, crop_end) = smp.crop_bounds(total);
        let has_crop = crop_start > 0 || crop_end < total;
        let trim_desc = if has_crop {
            let dur = crate::sample_deck::format_sample_time(crop_end - crop_start, sr);
            format!("Crop ({dur}) → new WAV")
        } else {
            "Set crop bounds before trimming".into()
        };
        let fade = |fade_in| {
            let frames = crate::sample_deck::compute_fade_frames_for_cursor(
                crop_start,
                crop_end,
                self.sample_ui().cursor_frame(),
                sr,
                None,
                fade_in,
            );
            crate::sample_deck::format_sample_time(frames, sr)
        };
        let normalize = SampleEditOp::DEFAULT_NORMALIZE;
        let rows = [
            (SampleEditOp::Trim, "Trim Crop → New WAV".into(), trim_desc),
            (
                normalize,
                normalize.command_label("Normalize Peak"),
                "Stereo-linked peak norm → new WAV".into(),
            ),
            (
                SampleEditOp::Reverse,
                "Reverse Audio & Slices".into(),
                "Reverse audio, bounds & slices → WAV".into(),
            ),
            (
                SampleEditOp::FadeIn { duration_ms: None },
                format!("Fade In ({})", fade(true)),
                "Hann fade-in (cursor or default)".into(),
            ),
            (
                SampleEditOp::FadeOut { duration_ms: None },
                format!("Fade Out ({})", fade(false)),
                "Hann fade-out (cursor or default)".into(),
            ),
        ];
        let target = module_sample_key(rack, zone, module);
        self.open_picker(Picker::indexed(
            format!("OFFLINE SAMPLE EDIT · {} (new WAV)", sample.name),
            rows,
            Some(if has_crop {
                &SampleEditOp::Trim
            } else {
                &normalize
            }),
            |edits| Purpose::SampleEdit { target, edits },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_midi_pad_mode_picker(&mut self) -> Result<Outcome> {
        use cadence_core::midi_map::MidiPadMode;
        let items: Vec<(Id, String, String)> = MidiPadMode::ALL
            .iter()
            .enumerate()
            .map(|(i, &mode)| {
                let desc = match mode {
                    MidiPadMode::Notes => "Play Rack kits & instruments directly with pad velocity",
                    MidiPadMode::Sections => "Pads 1–8 jump directly to Song Sections 1–8",
                    MidiPadMode::Mutes => "Pads 1–8 toggle Lane Mutes 1–8",
                };
                (i as Id, mode.label().into(), desc.into())
            })
            .collect();
        let current = MidiPadMode::ALL
            .iter()
            .position(|&m| m == self.config().midi_pad_mode)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::MidiPadMode,
            title: "PERFORMANCE PAD MODE".into(),
            list: FilterPicker::new(items, current),
            current: Some(current as Id),
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_midi_add_mapping_picker(&mut self) -> Result<Outcome> {
        use cadence_core::midi_map::{MidiTarget, MidiTransportAction};
        let mut targets: Vec<(MidiTarget, String)> = Vec::new();
        let mut items: Vec<(Id, String, String)> = Vec::new();
        let mut push_target = |target: MidiTarget, name: String, detail: String| {
            let idx = targets.len() as Id;
            targets.push((target, name.clone()));
            items.push((idx, name, detail));
        };

        // 1. Transport actions
        for action in MidiTransportAction::ALL {
            push_target(
                MidiTarget::Transport { action },
                format!("Transport · {}", action.label()),
                "Hardware button / encoder transport control".into(),
            );
        }

        // 2. Smart Macros (Project Macros M1–M8 + Focused Smart Macros 1–8)
        for slot in 0..cadence_core::macros::MAX_PROJECT_MACROS {
            let mname = self.project().macro_control(slot as u8).map_or_else(
                || cadence_core::macros::MacroControl::default_name(slot as u8),
                |m| m.name.clone(),
            );
            push_target(
                MidiTarget::ProjectMacro { slot },
                format!("Project Macro M{} · {mname}", slot + 1),
                "Fixed Project Macro dial M1–M8".into(),
            );
        }
        for slot in 0..cadence_core::macros::MAX_PROJECT_MACROS {
            push_target(
                MidiTarget::FocusedMacro { slot },
                format!("Smart Macro {} (Focused)", slot + 1),
                "Tracks focused Instrument/Effect/Channel or Project Macros".into(),
            );
        }

        // 3. Sections (all project sections, or slots 1–8)
        let sec_count = self.project().sections.len().max(8);
        for index in 0..sec_count {
            let label = self.project().sections.get(index).map_or_else(
                || format!("Section {}", index + 1),
                |s| format!("Section {} · {}", index + 1, s.name),
            );
            push_target(
                MidiTarget::LaunchSection { index },
                label,
                "Trigger section jump on launch boundary".into(),
            );
        }

        // 4. Master & Lanes (Gain / Mute / Solo / Bank Part launch)
        let master_gain = ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        };
        push_target(
            MidiTarget::Param {
                address: master_gain,
            },
            "Master · Gain".into(),
            "Master Rack output fader".into(),
        );
        let lane_count = self.project().lanes.len().max(4);
        for lane_index in 0..lane_count {
            let lane_name = self
                .project()
                .lanes
                .get(lane_index)
                .map_or_else(|| format!("Lane {}", lane_index + 1), |l| l.name.clone());
            push_target(
                MidiTarget::LaneGain { lane_index },
                format!("Lane {} Gain · {lane_name}", lane_index + 1),
                "Rack fader following arrangement lane order".into(),
            );
            push_target(
                MidiTarget::MuteLane { lane_index },
                format!("Mute Lane {} · {lane_name}", lane_index + 1),
                "Toggle lane mute".into(),
            );
            push_target(
                MidiTarget::SoloLane { lane_index },
                format!("Solo Lane {} · {lane_name}", lane_index + 1),
                "Toggle lane solo".into(),
            );
            if let Some(lane) = self.project().lanes.get(lane_index) {
                for (slot_index, launch) in lane.launch.iter().enumerate() {
                    let nname = self.lane_launch_label(lane.id, launch.node);
                    push_target(
                        MidiTarget::LaunchLaneSlot {
                            lane_index,
                            slot_index,
                        },
                        format!("Launch {lane_name} · {nname}"),
                        format!("Lane {} · Launch slot {}", lane_index + 1, slot_index + 1),
                    );
                }
            }
        }

        // 5. All automatable ParamRef targets across Rack, Zone, Module, Cable, Out,
        //    Send, Effect, Node, Lane, Song, and Section (shared SPOT with Macro Bind picker).
        for (address, label, current) in self.all_bindable_macro_targets() {
            if address == master_gain {
                continue;
            }
            push_target(
                MidiTarget::Param { address },
                label,
                format!("Direct parameter · {current}"),
            );
        }

        self.open_picker(Picker {
            purpose: Purpose::MidiAddMapping { targets },
            title: "ADD MIDI MAPPING".into(),
            list: FilterPicker::new(items, 0),
            current: None,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_output_picker(&mut self) -> Result<Outcome> {
        let inventory = &self.devices().inventory;
        let detail = match &inventory.active_output {
            Some(active) => format!("Follow OS default output (active: {active})"),
            None => "Follow OS default audio output device".into(),
        };
        let rows = std::iter::once((None, "System Default".into(), detail)).chain(
            audio_device_rows(&inventory.outputs, inventory.active_output.as_deref()),
        );
        self.open_picker(Picker::indexed(
            "AUDIO OUTPUT DEVICE",
            rows,
            Some(&self.config().audio_output_device),
            |devices| Purpose::AudioOutput { devices },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_input_picker(&mut self) -> Result<Outcome> {
        let rows = std::iter::once((
            None,
            "None".into(),
            "Disable audio input (no OS microphone stream opened)".into(),
        ))
        .chain(audio_device_rows(&self.devices().inventory.inputs, None));
        self.open_picker(Picker::indexed(
            "AUDIO INPUT DEVICE",
            rows,
            Some(&self.config().audio_input_device),
            |devices| Purpose::AudioInput { devices },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_sample_rate_picker(&mut self) -> Result<Outcome> {
        let active = self.devices().inventory.active_sample_rate;
        let detail = if active > 0 {
            format!(
                "Use hardware device default (active: {})",
                crate::devices::format_sample_rate(active)
            )
        } else {
            "Use hardware device default sample rate".into()
        };
        let rows = std::iter::once((None, "Auto (Device)".into(), detail)).chain(
            self.available_sample_rates().into_iter().map(|rate| {
                let suffix = if active == rate { " · Active" } else { "" };
                (
                    Some(rate),
                    crate::devices::format_sample_rate(rate),
                    format!("{rate} Hz{suffix}"),
                )
            }),
        );
        self.open_picker(Picker::indexed(
            "AUDIO SAMPLE RATE",
            rows,
            Some(&self.config().audio_sample_rate),
            |rates| Purpose::AudioSampleRate { rates },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_buffer_size_picker(&mut self) -> Result<Outcome> {
        let sr = self.effective_audio_sample_rate(0);
        let auto_fr = cadence_core::runtime::default_auto_buffer_frames(sr);
        let rows = std::iter::once((
            None,
            crate::devices::auto_buffer_label().into(),
            format!(
                "Default: {} at {}",
                crate::devices::format_buffer_latency(auto_fr, sr),
                crate::devices::format_sample_rate(sr)
            ),
        ))
        .chain(self.available_buffer_sizes().into_iter().map(|frames| {
            let detail = match frames {
                0..=128 => "Ultra-low latency · higher CPU sensitivity",
                129..=256 => "Low latency · responsive live performance",
                257..=512 => "Balanced studio latency & headroom",
                _ => "High safety headroom · prevents xruns",
            };
            (
                Some(frames),
                crate::devices::format_buffer_latency(frames, sr),
                detail.into(),
            )
        }));
        self.open_picker(Picker::indexed(
            "AUDIO BUFFER SIZE",
            rows,
            Some(&self.config().audio_buffer_size),
            |sizes| Purpose::AudioBufferSize { sizes },
        ));
        Ok(Outcome::default())
    }

    pub(crate) fn edit_graph_cable(&mut self, cable: GraphCable) -> Result<Outcome> {
        match cable {
            GraphCable::Send { source, target, .. } => {
                let mut ctx = self.workflow_context();
                ctx.rack = Some(RackRef::Rack(source));
                ctx.send_target = Some(target);
                self.begin_workflow_with_context(WorkflowKind::Send, ctx)
            }
            GraphCable::Modulation(id) => self.begin_workflow(WorkflowKind::EditModulation(id)),
            GraphCable::MacroBinding { index, binding } => {
                self.push_back();
                self.editor.workspace.focus_macro(
                    self.playback.project(),
                    usize::from(index),
                    Some(binding),
                );
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros))?;
                Ok(Outcome::default())
            }
            GraphCable::Duck(id) => self.begin_workflow(WorkflowKind::EditDuck(id)),
            GraphCable::BusRoute { rack, .. } => self.open_graph_route_rack_picker(rack),
            GraphCable::FilterEnv { device, .. } => {
                self.open_effect(device)?;
                if let Some(pos) = self.control_descriptors().iter().position(
                    |c| matches!(c.target, ControlTarget::FilterEnvSource(d) if d == device),
                ) {
                    self.set_control_cursor(pos);
                }
                Ok(Outcome::default())
            }
        }
    }

    fn open_picker(&mut self, mut picker: Picker) {
        picker.list.clamp_cursor(picker.list.entries.len());
        self.set_status(picker.choice_status());
        self.editor.overlays.open_picker(Box::new(picker));
    }

    pub fn picker_searching(&self) -> bool {
        self.overlays().picker().is_some_and(Picker::searching)
    }

    pub fn picker_query(&self) -> &str {
        self.overlays().picker().map_or("", Picker::query)
    }

    fn picker_audition(&self) -> Option<PickerAudition> {
        let picker = self.overlays().picker()?;
        if picker.searching() {
            return None;
        }
        let id = picker.choice(None)?;
        let (node, rack) = match picker.purpose {
            Purpose::Replace {
                what: Replacement::Node,
                ..
            }
            | Purpose::LaunchCycle
            | Purpose::FilterEnvSource { .. }
            | Purpose::PlaceExistingOnLane { .. } => (id, None),
            Purpose::Replace {
                what: Replacement::Rack,
                placement,
            } => (self.placement(placement)?.1.node, Some(id)),
            Purpose::ReplaceLaneRack { lane } => {
                let lane = self.lane(lane)?;
                let node = self
                    .selected_placement()
                    .and_then(|pid| self.placement(pid))
                    .filter(|(owner, _)| owner.id == lane.id)
                    .map(|(_, placement)| placement.node)
                    .or_else(|| lane.placements.first().map(|p| p.node))
                    .or_else(|| lane.launch.first().map(|entry| entry.node))?;
                (node, Some(id))
            }
            Purpose::BankAddLaunchable { lane } => (id, Some(self.lane(lane)?.rack)),
            _ => return None,
        };
        // Synthetic rows (New, Groove Bank) have no playable material.
        if node == 0
            || self.project().node_type(node).ok()? != NodeType::Notes
            || rack.is_some_and(|id| self.voice_rack(id).is_none())
        {
            return None;
        }
        Some(PickerAudition { node, rack })
    }

    pub(crate) fn picker_supports_audition(&self) -> bool {
        self.picker_audition().is_some()
    }

    pub fn picker_view(&self) -> Option<PickerView> {
        let picker = self.overlays().picker()?;
        Some(PickerView {
            title: picker.title.clone(),
            items: picker
                .visible()
                .map(|(id, name, detail)| {
                    (name.clone(), detail.clone(), Some(*id) == picker.current)
                })
                .collect(),
            cursor: picker.list.cursor,
            scroll_offset: picker.list.scroll_offset,
            filter: (picker.searching() || !picker.list.query.is_empty())
                .then(|| picker.list.query.clone()),
            searching: picker.searching(),
            audition: self.picker_supports_audition(),
        })
    }

    pub(crate) fn handle_picker(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(picker) = self.editor.overlays.picker_mut() else {
            return Ok(Outcome::default());
        };
        // Digits outside the filter address visible choices, including 0 for the tenth.
        if key.kind == KeyEventKind::Press
            && !picker.searching()
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            if let KeyCode::Char(c @ '0'..='9') = key.code {
                let row = if c == '0' {
                    9
                } else {
                    c as usize - '1' as usize
                };
                return self.choose_picked(Some(row));
            }
        }
        let searching = picker.searching();
        let outcome = picker.list.handle_key(key, Picker::matches);
        match outcome {
            FilterListKeyOutcome::CancelBrowser => {
                let message = picker.purpose.cancel_message();
                self.editor.overlays.take_picker();
                let out = if self.is_any_auditioning() {
                    self.apply(Action::StopAudition)?
                } else {
                    Outcome::default()
                };
                self.set_status(message);
                return Ok(out);
            }
            FilterListKeyOutcome::CommitBrowser => return self.choose_picked(None),
            FilterListKeyOutcome::Unhandled => {}
            FilterListKeyOutcome::Ignored
            | FilterListKeyOutcome::PreviewChanged
            | FilterListKeyOutcome::SearchStarted
            | FilterListKeyOutcome::ToggleTransport => {
                if searching != picker.searching()
                    || outcome == FilterListKeyOutcome::PreviewChanged
                {
                    let status = picker.choice_status();
                    self.set_status(status);
                }
                return Ok(Outcome::default());
            }
        }
        if let Some(crate::commands::browser::PickerVerb::Audition) =
            crate::commands::browser::PickerVerb::resolve(key)
        {
            if let Some(PickerAudition { node, rack }) = self.picker_audition() {
                return self.apply(AuditionRequest::Picker { node, rack });
            }
        }
        Ok(Outcome::default())
    }

    pub(crate) fn choose_picked(&mut self, index: Option<usize>) -> Result<Outcome> {
        let Some(picker) = self.overlays().picker() else {
            return Ok(Outcome::default());
        };
        let Some(chosen) = picker.choice(index) else {
            let count = picker.list.visible_count(Picker::matches);
            let message = match index {
                Some(digit) if count > 0 => format!(
                    "Choice {} out of range (1..={count})",
                    digit.saturating_add(1)
                ),
                _ => "No matching choices · try a different filter".into(),
            };
            self.set_status(message);
            return Ok(Outcome::default());
        };
        let picker = self.editor.overlays.take_picker().context("No picker")?;
        let mut out = if self.is_any_auditioning() {
            self.apply(Action::StopAudition)?
        } else {
            Outcome::default()
        };
        let edit = match picker.purpose {
            Purpose::Replace { placement, what } => {
                self.replace_on_placement(placement, what, chosen)?
            }
            Purpose::ReplaceLaneRack { lane } => self.replace_lane_rack(lane, chosen)?,
            Purpose::PlacementContext { placement, choices } => {
                let mode = *choices
                    .get(chosen as usize)
                    .context("Context mode choice missing")?;
                self.apply(Action::UpdatePlacement {
                    placement,
                    node: None,
                    start_step: None,
                    length_steps: None,
                    phase: None,
                    offset_steps: None,
                    context: Some(mode),
                    voice: None,
                })?
            }
            Purpose::PinValue { scope, targets } => {
                let address = *targets
                    .get(chosen as usize)
                    .context("Target parameter missing")?;
                self.begin_pin_value_input(ScorePin { scope, address })?
            }
            Purpose::SectionConductorSlot { slot } => self.begin_param_value_input(
                ParamRef::Section {
                    section: chosen,
                    slot,
                },
                String::new(),
            )?,
            Purpose::BankAddLaunchable { lane } => {
                let (res, node) = if chosen == 0 {
                    let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
                    let name = crate::unique_name_in(
                        &format!("{lane_name} clip"),
                        self.project().nodes.iter().filter_map(Node::name_str),
                    );
                    let steps = self.project().time_signature_at(0).steps_per_bar();
                    let ids = self.document().fresh_ids(1)?;
                    let node_id = ids[0];
                    let res = self.apply(Write::Project(
                        vec![
                            Edit::PutNode {
                                node: Node {
                                    id: node_id,
                                    name: Some(name.clone()),
                                    body: NodeBody::Notes {
                                        length_steps: steps.max(1) as u32,
                                        events: Vec::new(),
                                    },
                                },
                            },
                            Edit::AddLaunchable {
                                lane,
                                entry: Launchable::new(node_id),
                            },
                        ],
                        format!("Created '{name}' and added to {lane_name} launch"),
                    ))?;
                    (res, node_id)
                } else {
                    (
                        self.apply(Action::AddLaunchable {
                            lane,
                            entry: Launchable::new(chosen),
                        })?,
                        chosen,
                    )
                };
                self.focus_bank_part(crate::workspace::BankTarget::Added { lane, node });
                res
            }
            Purpose::LaunchCycle => self.apply(Action::SetTiming {
                launch: Some(cadence_core::material::Boundary::Cycle { node: chosen }),
                edits: None,
                late_tolerance_steps: None,
            })?,
            Purpose::FilterEnvSource { device } => {
                let next = (chosen != 0).then_some(chosen);
                self.set_filter_env_source(device, next)?
            }
            Purpose::GraphRouteRack { rack } => {
                let output = if chosen == 0 {
                    RackRef::Master
                } else {
                    RackRef::Rack(chosen)
                };
                self.apply(Action::SetRackOutput { rack, output })?
            }
            Purpose::GraphEditCable { cables } => {
                let cable = *cables
                    .get(chosen as usize)
                    .context("Cable choice missing")?;
                self.edit_graph_cable(cable)?
            }
            Purpose::GraphDeleteCable { cables } => {
                let cable = *cables
                    .get(chosen as usize)
                    .context("Cable choice missing")?;
                self.unlink_graph_cable(cable)?
            }
            Purpose::RackAddModule {
                rack,
                zone_id,
                kinds,
            } => {
                let kind = *kinds
                    .get(chosen as usize)
                    .context("Module choice missing")?;
                self.apply(Action::RackAddModule {
                    rack,
                    zone: zone_id,
                    kind,
                    name: None,
                })?
            }
            Purpose::RackAddZone { rack } => match chosen {
                0 => self.apply(Request::ZoneTemplate(
                    rack,
                    crate::zones::AddZoneTemplate::BlankSampler,
                ))?,
                1 => self.apply(Request::ZoneTemplate(
                    rack,
                    crate::zones::AddZoneTemplate::SynthPad,
                ))?,
                2 => self.apply(Request::ZoneTemplate(
                    rack,
                    crate::zones::AddZoneTemplate::BlankModular,
                ))?,
                3 => self.begin_sample_browser(browser::BrowserTarget::AddZone { rack })?,
                4 => self.open_rack_zone_preset_picker(rack, false)?,
                5 => self.open_rack_zone_preset_picker(rack, true)?,
                6 => self.begin_workflow(WorkflowKind::ZoneImportFolder(rack))?,
                7 => self.apply(Request::ZoneTemplate(
                    rack,
                    crate::zones::AddZoneTemplate::BlankSynthKit,
                ))?,
                _ => Outcome::default(),
            },
            Purpose::RackZonePreset {
                rack,
                replace_active,
                preset_ids,
            } => {
                let preset_id = preset_ids
                    .get(chosen as usize)
                    .cloned()
                    .context("Preset choice missing")?;
                if replace_active {
                    self.apply(Action::ZoneLoadPreset {
                        rack: Some(rack),
                        preset: preset_id.clone(),
                    })?
                } else {
                    self.apply(Request::ZonePreset(rack, preset_id.clone()))?
                }
            }
            Purpose::RackConnectCable {
                rack,
                zone_id,
                from_module,
                targets,
            } => {
                let &(to_module, to_port) = targets
                    .get(chosen as usize)
                    .context("Cable target choice missing")?;
                self.begin_rack_cable_amount_input(rack, zone_id, from_module, to_module, to_port)?
            }
            Purpose::RackRepatchCable {
                rack,
                zone_id,
                cable_id,
                targets,
            } => {
                let &(to_module, to_port) = targets
                    .get(chosen as usize)
                    .context("Cable target choice missing")?;
                self.apply(Request::Repatch {
                    rack,
                    zone: zone_id,
                    cable: cable_id,
                    to_module,
                    to_port,
                })?
            }
            Purpose::RackSelectCable { rack, zone_id } => {
                let cid = u16::try_from(chosen).context("Invalid cable ID")?;
                ensure!(
                    self.editor.workspace.select_patchbay_cable(
                        self.playback.project(),
                        rack,
                        zone_id,
                        cid
                    ),
                    "Cable or zone changed"
                );
                self.begin_param_value_input(
                    ParamRef::Cable {
                        rack,
                        zone: zone_id,
                        cable: cid,
                    },
                    String::new(),
                )?
            }
            Purpose::MacroBindTarget { slot, targets } => {
                let target = *targets
                    .get(chosen as usize)
                    .context("Binding target missing")?;
                let res = self.apply(Action::BindMacro {
                    index: slot,
                    target,
                    min: 0.0,
                    max: 1.0,
                })?;
                let binding = self
                    .project()
                    .macro_control(slot)
                    .and_then(|m| m.bindings.iter().position(|b| b.target == target));
                self.editor.workspace.focus_macro(
                    self.playback.project(),
                    usize::from(slot),
                    binding,
                );
                res
            }
            Purpose::LinkMenu { actions } => {
                let action = actions
                    .get(chosen as usize)
                    .cloned()
                    .context("Link menu choice missing")?;
                self.execute_link_menu_action(action)?
            }
            Purpose::Workflow { rack, kinds } => {
                let kind = *kinds
                    .get(chosen as usize)
                    .context("Workflow choice missing")?;
                let mut ctx = self.workflow_context();
                if let Some(rack) = rack {
                    ctx.rack = Some(rack);
                }
                self.begin_workflow_with_context(kind, ctx)?
            }
            Purpose::MidiPort { is_input, ports } => {
                let port = ports
                    .get(chosen as usize)
                    .cloned()
                    .context("MIDI port choice missing")?;
                if is_input {
                    self.set_midi_in_port_choice(port)
                } else {
                    self.set_midi_out_port_choice(port)
                }
            }
            Purpose::MidiProfile => {
                use cadence_core::midi_map::MidiProfile;
                match chosen {
                    100 => {
                        self.open_file_hub_for_midi_profile_load();
                        Outcome::default()
                    }
                    101 => {
                        self.open_file_hub_for_midi_profile_save();
                        Outcome::default()
                    }
                    idx => {
                        let id = *MidiProfile::BUILTIN_IDS
                            .get(idx as usize)
                            .context("MIDI profile choice missing")?;
                        self.request_switch_midi_profile(id)
                    }
                }
            }
            Purpose::MidiPadMode => {
                use cadence_core::midi_map::MidiPadMode;
                let mode = *MidiPadMode::ALL
                    .get(chosen as usize)
                    .context("MIDI pad mode choice missing")?;
                self.set_midi_pad_mode_choice(mode)
            }
            Purpose::MidiAddMapping { targets } => {
                let (target, label) = targets
                    .get(chosen as usize)
                    .cloned()
                    .context("MIDI mapping target missing")?;
                self.arm_midi_learn_target(target, label)
            }
            Purpose::AudioOutput { devices } => {
                let dev = devices
                    .get(chosen as usize)
                    .cloned()
                    .context("Audio output choice missing")?;
                self.configure_audio_output(crate::preferences::OutputEdit::Device(dev))?
            }
            Purpose::AudioInput { devices } => {
                let dev = devices
                    .get(chosen as usize)
                    .cloned()
                    .context("Audio input choice missing")?;
                self.configure_audio_input([crate::preferences::InputEdit::Device(dev)])?
            }
            Purpose::AudioSampleRate { rates } => {
                let rate = *rates
                    .get(chosen as usize)
                    .context("Audio sample rate choice missing")?;
                self.configure_audio_output(crate::preferences::OutputEdit::SampleRate(rate))?
            }
            Purpose::AudioBufferSize { sizes } => {
                let size = *sizes
                    .get(chosen as usize)
                    .context("Audio buffer size choice missing")?;
                self.configure_audio_output(crate::preferences::OutputEdit::BufferSize(size))?
            }
            Purpose::SliceToKit { rack, zone, module } => match chosen {
                0 => self.apply(Action::SliceToRackKit {
                    rack,
                    zone,
                    module,
                    replace_existing: false,
                    create_node: true,
                    choke_group: Some(1),
                    kit_name: None,
                })?,
                1 => self.apply(Action::SliceToRackKit {
                    rack,
                    zone,
                    module,
                    replace_existing: false,
                    create_node: false,
                    choke_group: Some(1),
                    kit_name: None,
                })?,
                2 => self.apply(Action::SliceToRackKit {
                    rack,
                    zone,
                    module,
                    replace_existing: true,
                    create_node: false,
                    choke_group: Some(1),
                    kit_name: None,
                })?,
                _ => Outcome::default(),
            },
            Purpose::SampleEdit { target, edits } => {
                let edit = *edits
                    .get(chosen as usize)
                    .context("Sample operation missing")?;
                self.apply(StudioCommand::Sample {
                    target,
                    command: SampleCommand::Process(edit),
                })?
            }
            Purpose::MoveEffectToRack { device_id } => {
                let target = if chosen == 0 {
                    RackRef::Master
                } else {
                    RackRef::Rack(chosen)
                };
                let position = self.rack_chain(target).len();
                let (owner, _) = self
                    .project()
                    .device(device_id)
                    .context("Effect device missing")?;
                if owner == target {
                    self.set_status("Effect already on that rack");
                    Outcome::default()
                } else {
                    let res = self.apply(Action::MoveEffect {
                        device: device_id,
                        rack: target,
                        position,
                    })?;
                    self.set_selected_rack(target);
                    if matches!(self.detail(), Detail::Effect(id) if id == device_id) {
                        self.show_detail(Detail::Effect(device_id));
                    }
                    res
                }
            }
            Purpose::PlaceExistingOnLane { lane, start_step } => {
                if chosen == 0 {
                    self.create_and_place_pattern_on_lane(lane, start_step)?
                } else {
                    self.place_existing_node_on_lane(lane, chosen, start_step)?
                }
            }
            Purpose::MaterialAddStage { tile, bodies } => {
                let (name, body) = bodies
                    .get(chosen as usize)
                    .cloned()
                    .context("Stage choice missing")?;
                self.insert_material_stage(tile, name, body)?
            }
            Purpose::MaterialSwapSideInput {
                tile,
                target_node,
                side_index,
            } => {
                let mut node = self
                    .project()
                    .node(target_node)
                    .cloned()
                    .context("Stage node missing")?;
                let new_name = self
                    .project()
                    .node(chosen)
                    .map_or_else(|| "Node".into(), Node::display_name);
                let cadence_core::material::NodeBody::Apply { ref mut side, .. } = node.body else {
                    bail!("Selected stage no longer has a side input");
                };
                let slot = side.get_mut(side_index).context("Side input missing")?;
                if *slot == chosen {
                    return Ok(out);
                }
                *slot = chosen;
                let scope = self.lenses().material_state().edit_scope;
                let authored = scope.authored_stage_id(self.project(), target_node);
                let label = format!("Swapped side input on {} → {new_name}", node.display_name());
                let out = self.apply(Write::Material(vec![Edit::PutNode { node }], label))?;
                let effective = self
                    .project()
                    .resolve_node_override(scope.override_scope(), authored)
                    .0;
                self.select_material_stage_in_tile(tile, effective, None, false)?;
                out
            }
            Purpose::MaterialJumpUse { targets } => {
                let &(lane_id, placement_id, start_step) = targets
                    .get(chosen as usize)
                    .context("Placement target missing")?;
                if let Some(arr_tile) = self.layout().find_kind(DeckKind::Arrange) {
                    self.focus_tile(arr_tile);
                }
                self.select_arrange_placement(lane_id, placement_id, start_step);
                self.sync_view();
                self.set_status(format!("Jumped to placement at step {}", start_step + 1));
                Outcome::default()
            }
        };
        out.merge(edit);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_picker_only_offers_audition_for_playable_material() {
        let mut app = App::new_in_memory(Project::demo(), "placements.json".into()).unwrap();
        let lane = app.project().lanes[0].id;
        app.open_place_existing_on_lane_picker(lane, 0).unwrap();
        assert!(!app.picker_view().unwrap().audition);
        app.press_key("A").unwrap();
        assert!(!app.is_auditioning());
        app.press_key("Down").unwrap();
        assert!(app.picker_view().unwrap().audition);
        app.press_key("A").unwrap();
        assert!(app.is_auditioning());
        app.press_key("Esc").unwrap();
        assert!(!app.is_auditioning());
    }

    #[test]
    fn quick_digit_range_and_choose_hint_track_visible_count() {
        assert_eq!(quick_digit_range(0), None);
        assert_eq!(quick_digit_range(1).as_deref(), Some("1"));
        assert_eq!(quick_digit_range(5).as_deref(), Some("1–5"));
        assert_eq!(quick_digit_range(9).as_deref(), Some("1–9"));
        assert_eq!(quick_digit_range(10).as_deref(), Some("1–9, 0"));
        assert_eq!(quick_digit_range(14).as_deref(), Some("1–9, 0"));

        assert_eq!(quick_digit_choose_hint(0, "/"), "Enter");
        assert_eq!(quick_digit_choose_hint(1, "/"), "1/Enter");
        assert_eq!(quick_digit_choose_hint(5, "/"), "1–5/Enter");
        assert_eq!(quick_digit_choose_hint(9, "/"), "1–9/Enter");
        assert_eq!(quick_digit_choose_hint(10, "/"), "1–9, 0/Enter");
    }
}
