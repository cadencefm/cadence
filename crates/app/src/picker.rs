//! Pickers: a list over the working deck that filters as you type after `/`,
//! chooses with a digit or Enter, and auditions with `A`.
use super::links_ui::LinkMenuAction;
use super::verbs::Replace;
use super::*;
use crate::layout::TileId;
use crate::view::GraphCable;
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

/// Format the bottom hint-bar choose shortcut (`"1/Enter"`, `"1–5/Enter"`, `"1–9, 0/Enter"`, or `"Enter"`).
pub(crate) fn quick_digit_choose_hint(count: usize) -> String {
    match quick_digit_range(count) {
        Some(range) => format!("{range}/Enter"),
        None => "Enter".into(),
    }
}

#[derive(Clone, Debug)]
pub(super) enum Purpose {
    Replace {
        placement: Id,
        what: Replace,
    },
    ReplaceLaneRack {
        lane: Id,
    },
    PlacementContext {
        placement: Id,
        choices: Vec<ContextMode>,
    },
    PinSectionValue {
        section: Id,
        targets: Vec<ParamRef>,
    },
    PinInstanceValue {
        instance: Id,
        targets: Vec<ParamRef>,
    },
    SectionConductorSlot {
        slot: ConductorSlotParam,
        sections: Vec<Id>,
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
    GraphAdd,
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
        cables: Vec<u16>,
    },
    MacroBindTarget {
        slot: u8,
        targets: Vec<ParamRef>,
    },
    LinkMenu {
        actions: Vec<LinkMenuAction>,
    },
    MixerAdd {
        rack: RackRef,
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
        rack: Id,
        zone: u16,
        module: u16,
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
            Self::PinSectionValue { .. } | Self::PinInstanceValue { .. } => "No value pinned",
            Self::SectionConductorSlot { .. } => "Section conductor unchanged",
            Self::MacroBindTarget { .. } => "No binding added",
            Self::LinkMenu { .. } => "Links unchanged",
            Self::MixerAdd { .. } | Self::GraphAdd => "Nothing added",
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

    pub(crate) fn supports_audition(&self) -> bool {
        matches!(
            self,
            Self::Replace { .. }
                | Self::ReplaceLaneRack { .. }
                | Self::BankAddLaunchable { .. }
                | Self::PlaceExistingOnLane { .. }
                | Self::LaunchCycle
                | Self::FilterEnvSource { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub(super) struct Picker {
    purpose: Purpose,
    title: String,
    /// Each choice: its ID, name and a short description.
    items: Vec<(Id, String, String)>,
    current: Option<Id>,
    query: String,
    pub(crate) searching: bool,
    cursor: usize,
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

impl Picker {
    #[cfg(test)]
    pub(crate) fn purpose(&self) -> &Purpose {
        &self.purpose
    }

    pub(crate) fn visible_len(&self) -> usize {
        self.visible().len()
    }

    #[inline]
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(crate) fn set_cursor(&mut self, row: usize) {
        let len = self.visible_len();
        self.cursor = row.min(len.saturating_sub(1));
    }

    fn visible(&self) -> Vec<&(Id, String, String)> {
        let trimmed = self.query.trim().to_lowercase();
        if trimmed.is_empty() {
            return self.items.iter().collect();
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        self.items
            .iter()
            .filter(|(_, name, _)| {
                let lower = name.to_lowercase();
                tokens.iter().all(|tok| lower.contains(tok))
            })
            .collect()
    }
}

impl App {
    /// Items for a replace picker. Nodes are listed by their relation to `current`:
    /// the current one, then what derives from it, then what it is made of, then the rest.
    fn replace_picker_items(&self, what: Replace, current: Id) -> Vec<(Id, String, String)> {
        match what {
            Replace::Node => {
                let project = self.doc.project();
                let counts = project.pointer_counts();
                let current_name = project
                    .node(current)
                    .map_or_else(String::new, Node::display_name);
                let mut ranked: Vec<(u8, (Id, String, String))> = project
                    .nodes
                    .iter()
                    .filter(|n| {
                        (n.is_named()
                            || counts.get(&n.id).copied().unwrap_or(0) >= 2
                            || n.id == current)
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
            Replace::Rack => self
                .doc
                .project()
                .racks
                .iter()
                .filter_map(|r| {
                    let voice = r.voice.as_ref()?;
                    let zones = voice.zones.len();
                    let mods: usize = voice.zones.iter().map(|z| z.modules.len()).sum();
                    Some((r.id, r.name.clone(), format!("Rack · {zones}z/{mods}m")))
                })
                .collect(),
        }
    }

    pub(super) fn open_replace(&mut self, placement: Id, what: Replace) -> Result<Outcome> {
        let (lane, p) = self.placement(placement).context("Placement missing")?;
        let bar = self
            .doc
            .project()
            .bar_map()
            .bar_at_step(p.start_step.max(0) as u64)
            .bar
            + 1;
        let (title, current) = match what {
            Replace::Node => (format!("REPLACE NODE · {} · bar {bar}", lane.name), p.node),
            Replace::Rack => (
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
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor,
        });
        Ok(Outcome::default())
    }

    pub(super) fn open_replace_lane_rack(&mut self, lane_id: Id) -> Result<Outcome> {
        let lane = self.lane(lane_id).context("Lane missing")?;
        let lane_name = lane.name.clone();
        let current = lane.rack;
        let items = self.replace_picker_items(Replace::Rack, current);
        let cursor = items
            .iter()
            .position(|(id, _, _)| *id == current)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::ReplaceLaneRack { lane: lane_id },
            title: format!("REBIND SOUND · {lane_name}"),
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_placement_context_picker(&mut self, placement: Id) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let home = block.home;
        let (lane, p) = self.placement(placement).context("Placement missing")?;
        let lane_name = lane.name.clone();
        let current_mode = p.context;
        let choices = self.context_mode_candidates(home);
        let items: Vec<(Id, String, String)> = choices
            .iter()
            .enumerate()
            .map(|(idx, &mode)| {
                let label = self.format_context_mode(mode);
                let detail = match mode {
                    ContextMode::Follow => {
                        "Follows surrounding section or song harmony, key, tempo & feel".into()
                    }
                    ContextMode::Own => {
                        "Uses its owning section's harmony, key, tempo & feel".into()
                    }
                    ContextMode::Instance(_) => {
                        "Always resolves against this section instance's context".into()
                    }
                };
                (idx as Id, label, detail)
            })
            .collect();
        let current_idx = choices.iter().position(|&m| m == current_mode).unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::PlacementContext { placement, choices },
            title: format!("PLACEMENT CONTEXT · {lane_name}"),
            items,
            current: Some(current_idx as Id),
            query: String::new(),
            searching: false,
            cursor: current_idx,
        });
        self.status = "Placement context · ↑/↓ select · Enter applies · Esc cancels".into();
        Ok(Outcome::default())
    }

    pub(crate) fn open_pin_section_value_picker(&mut self, section: Id) -> Result<Outcome> {
        let sec = self
            .doc
            .project()
            .section(section)
            .context("Section missing")?;
        let sec_name = sec.name.clone();
        let existing: Vec<(ParamRef, f32)> = sec.values.clone();
        let all = self.all_bindable_macro_targets();
        ensure!(
            !all.is_empty(),
            "No parameters available to pin in this project yet"
        );
        let mut targets = Vec::with_capacity(all.len());
        let mut items = Vec::with_capacity(all.len());
        for (addr, name, cur) in all {
            let detail = match existing.iter().find(|(a, _)| *a == addr) {
                Some((_, v)) => format!("{} · [pinned]", self.format_param(addr, *v)),
                None => cur,
            };
            let idx = targets.len() as Id;
            targets.push(addr);
            items.push((idx, name, detail));
        }
        self.open_picker(Picker {
            purpose: Purpose::PinSectionValue { section, targets },
            title: format!("PIN VALUE ON SECTION · {sec_name}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status =
            format!("Pin parameter on '{sec_name}' · / search · Enter enters value · Esc cancels");
        Ok(Outcome::default())
    }

    pub(crate) fn open_pin_instance_value_picker(&mut self, instance: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let inst = project
            .instance(instance)
            .context("Section instance missing")?;
        let sec_name = project
            .section(inst.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        let bar = project
            .bar_map()
            .bar_at_step(u64::from(inst.start_step))
            .bar
            + 1;
        let existing: Vec<(ParamRef, f32)> = inst.values.clone();
        let all = self.all_bindable_macro_targets();
        ensure!(
            !all.is_empty(),
            "No parameters available to pin in this project yet"
        );
        let mut targets = Vec::with_capacity(all.len());
        let mut items = Vec::with_capacity(all.len());
        for (addr, name, cur) in all {
            let detail = match existing.iter().find(|(a, _)| *a == addr) {
                Some((_, v)) => format!("{} · [pinned]", self.format_param(addr, *v)),
                None => cur,
            };
            let idx = targets.len() as Id;
            targets.push(addr);
            items.push((idx, name, detail));
        }
        self.open_picker(Picker {
            purpose: Purpose::PinInstanceValue { instance, targets },
            title: format!("PIN VALUE ON {sec_name} @ BAR {bar}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = format!(
            "Pin parameter on '{sec_name}' @ bar {bar} · / search · Enter enters value · Esc cancels"
        );
        Ok(Outcome::default())
    }

    pub(crate) fn open_section_conductor_slot_picker(
        &mut self,
        slot: ConductorSlotParam,
    ) -> Result<Outcome> {
        let sections: Vec<Id> = self.doc.project().sections.iter().map(|s| s.id).collect();
        ensure!(
            !sections.is_empty(),
            "Create a section before setting section {}",
            slot.label().to_lowercase()
        );
        if sections.len() == 1 {
            return self.begin_param_value_input(
                ParamRef::Section {
                    section: sections[0],
                    slot,
                },
                String::new(),
            );
        }
        let items: Vec<(Id, String, String)> = sections
            .iter()
            .enumerate()
            .filter_map(|(idx, &sid)| {
                let sec = self.doc.project().section(sid)?;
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
                Some((idx as Id, sec.name.clone(), cur))
            })
            .collect();
        self.open_picker(Picker {
            purpose: Purpose::SectionConductorSlot { slot, sections },
            title: format!("SET SECTION {}", slot.label().to_ascii_uppercase()),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = format!(
            "Choose section for {} · Enter sets value · Esc cancels",
            slot.label()
        );
        Ok(Outcome::default())
    }

    pub(super) fn open_bank_add_launchable_picker(&mut self, lane: Id) -> Result<Outcome> {
        let lane_obj = self.lane(lane).context("Lane missing")?;
        ensure!(
            lane_obj.launch.len() < cadence_core::material::MAX_LANE_LAUNCHABLES,
            "Lane '{}' already has {} launchable slots",
            lane_obj.name,
            cadence_core::material::MAX_LANE_LAUNCHABLES
        );
        let lane_name = lane_obj.name.clone();
        let existing: HashSet<Id> = lane_obj.launch.iter().map(|e| e.node).collect();
        let project = self.doc.project();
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
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_move_effect_rack_picker(&mut self, device_id: Id) -> Result<Outcome> {
        let (owner, dev) = self
            .doc
            .project()
            .device(device_id)
            .context("Effect device missing")?;
        let dev_name = dev.name.clone();
        let mut items: Vec<(Id, String, String)> = self
            .doc
            .project()
            .racks
            .iter()
            .map(|r| {
                let is_cur = owner == RackRef::Rack(r.id);
                let detail = if is_cur {
                    format!("{} · current ({} FX)", r.role.label(), r.chain.len())
                } else {
                    format!("{} · {} FX", r.role.label(), r.chain.len())
                };
                (r.id, r.name.clone(), detail)
            })
            .collect();
        let master_fx = self.doc.project().master.chain.len();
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
            items,
            current,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_place_existing_on_lane_picker(
        &mut self,
        lane: Id,
        start_step: u32,
    ) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let project = self.doc.project();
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
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_material_add_stage_picker(
        &mut self,
        tile: TileId,
        anchor_node: Id,
    ) -> Result<Outcome> {
        use cadence_core::material::{ArpMode, NodeBody, NodeType, TransformOp, ValueUnit};

        let project = self.doc.project();
        let anchor = project.node(anchor_node).context("Material node missing")?;
        let anchor_name = anchor.display_name();
        let anchor_type = project.node_type(anchor_node)?;

        let first_of_type = |want: NodeType| -> Option<Id> {
            project
                .nodes
                .iter()
                .find(|n| {
                    n.id != anchor_node
                        && !self.node_depends_on(n.id, anchor_node)
                        && project.node_type(n.id).ok() == Some(want)
                })
                .map(|n| n.id)
        };

        let mut choices: Vec<(String, String, NodeBody)> = Vec::new();
        let mut push = |suffix: &str, detail: &str, body: NodeBody| {
            choices.push((suffix.to_string(), detail.to_string(), body));
        };

        match anchor_type {
            NodeType::Notes => {
                push(
                    "Variation",
                    "Step-level delta overrides over base notes",
                    NodeBody::Variation {
                        base: anchor_node,
                        changes: Vec::new(),
                    },
                );
                if let Some(deg_id) = first_of_type(NodeType::Values(ValueUnit::Degrees)) {
                    push(
                        "Follow",
                        "Move notes along a harmonic Degrees contour",
                        NodeBody::Apply {
                            op: TransformOp::Follow,
                            bypassed: false,
                            main: anchor_node,
                            side: vec![deg_id],
                        },
                    );
                }
                push(
                    "Arp Up ×2",
                    "Arpeggiate chords at double rate",
                    NodeBody::Apply {
                        op: TransformOp::Arp {
                            mode: ArpMode::Up,
                            rate: 2,
                        },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Transpose +12st",
                    "Shift pitch up one octave",
                    NodeBody::Apply {
                        op: TransformOp::Transpose { semitones: 12 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Transpose -12st",
                    "Shift pitch down one octave",
                    NodeBody::Apply {
                        op: TransformOp::Transpose { semitones: -12 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                if let Some(rhythm_id) = first_of_type(NodeType::Rhythm) {
                    push(
                        "Mask",
                        "Gate notes using a Rhythm side input",
                        NodeBody::Apply {
                            op: TransformOp::Mask,
                            bypassed: false,
                            main: anchor_node,
                            side: vec![rhythm_id],
                        },
                    );
                }
                if let Some(norm_id) = first_of_type(NodeType::Values(ValueUnit::Normalized)) {
                    push(
                        "Shape",
                        "Sculpt note velocity & gate from Values",
                        NodeBody::Apply {
                            op: TransformOp::Shape,
                            bypassed: false,
                            main: anchor_node,
                            side: vec![norm_id],
                        },
                    );
                }
                push(
                    "Range Fold",
                    "Fold pitches cleanly into one octave band (C3..C5)",
                    NodeBody::Apply {
                        op: TransformOp::RangeFold {
                            low_midi: 48,
                            high_midi: 72,
                        },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Swing 18%",
                    "Delay off-beat 16ths for pocket groove",
                    NodeBody::Apply {
                        op: TransformOp::Swing { amount: 0.18 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Chance 75%",
                    "Deterministic probability gate per step",
                    NodeBody::Apply {
                        op: TransformOp::Chance {
                            probability: 0.75,
                            seed: 1,
                        },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Ratchet ×2",
                    "Subdivide active hits into rapid retriggers",
                    NodeBody::Apply {
                        op: TransformOp::Ratchet { count: 2 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Velocity 85%",
                    "Scale dynamic intensity across all events",
                    NodeBody::Apply {
                        op: TransformOp::Velocity { scale: 0.85 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Shift +1",
                    "Rotate phrase forward by 1 step",
                    NodeBody::Apply {
                        op: TransformOp::Shift { steps: 1 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Reverse",
                    "Mirror phrase backward across its period",
                    NodeBody::Apply {
                        op: TransformOp::Reverse,
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Time Scale ×2",
                    "Double-time playback speed",
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num: 2, den: 1 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Time Scale ÷2",
                    "Half-time playback speed",
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num: 1, den: 2 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                if let Some(other_notes) = first_of_type(NodeType::Notes) {
                    push(
                        "Every 2",
                        "Alternate every 2nd cycle with another Notes node",
                        NodeBody::Apply {
                            op: TransformOp::Every { interval: 2 },
                            bypassed: false,
                            main: anchor_node,
                            side: vec![other_notes],
                        },
                    );
                    push(
                        "Stack",
                        "Layer another Notes stream polyphonically",
                        NodeBody::Apply {
                            op: TransformOp::Stack,
                            bypassed: false,
                            main: anchor_node,
                            side: vec![other_notes],
                        },
                    );
                    push(
                        "Concat",
                        "Play sequentially followed by another Notes node",
                        NodeBody::Apply {
                            op: TransformOp::Concat,
                            bypassed: false,
                            main: anchor_node,
                            side: vec![other_notes],
                        },
                    );
                }
            }
            NodeType::Rhythm => {
                push(
                    "Shift +1",
                    "Rotate pulse forward by 1 step",
                    NodeBody::Apply {
                        op: TransformOp::Shift { steps: 1 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Chance 75%",
                    "Deterministic probability gate per hit",
                    NodeBody::Apply {
                        op: TransformOp::Chance {
                            probability: 0.75,
                            seed: 1,
                        },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Reverse",
                    "Mirror rhythm pattern backward",
                    NodeBody::Apply {
                        op: TransformOp::Reverse,
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Time Scale ×2",
                    "Double-time pulse speed",
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num: 2, den: 1 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Time Scale ÷2",
                    "Half-time pulse speed",
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num: 1, den: 2 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
            }
            NodeType::Values(unit) => {
                if unit == ValueUnit::Degrees {
                    if let Some(rhythm_id) = first_of_type(NodeType::Rhythm) {
                        push(
                            "Notes From Values",
                            "Sample Degrees contour on a Rhythm pulse into Notes",
                            NodeBody::Apply {
                                op: TransformOp::NotesFromValues {
                                    degree_offset: 0,
                                    velocity: 0.85,
                                    gate: 0.8,
                                },
                                bypassed: false,
                                main: anchor_node,
                                side: vec![rhythm_id],
                            },
                        );
                    }
                }
                push(
                    "Shift +1",
                    "Rotate contour forward by 1 step",
                    NodeBody::Apply {
                        op: TransformOp::Shift { steps: 1 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Reverse",
                    "Mirror contour backward",
                    NodeBody::Apply {
                        op: TransformOp::Reverse,
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Time Scale ×2",
                    "Double-time curve rate",
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num: 2, den: 1 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
                push(
                    "Time Scale ÷2",
                    "Half-time curve rate",
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num: 1, den: 2 },
                        bypassed: false,
                        main: anchor_node,
                        side: Vec::new(),
                    },
                );
            }
        }

        let items: Vec<(Id, String, String)> = choices
            .iter()
            .enumerate()
            .map(|(idx, (suffix, detail, _))| (idx as Id, suffix.clone(), detail.clone()))
            .collect();
        let bodies: Vec<(String, NodeBody)> = choices
            .into_iter()
            .map(|(suffix, _, body)| (format!("{anchor_name} · {suffix}"), body))
            .collect();
        self.open_picker(Picker {
            purpose: Purpose::MaterialAddStage { tile, bodies },
            title: format!("ADD STAGE AFTER {anchor_name}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_material_side_input_picker(
        &mut self,
        tile: TileId,
        target_node: Id,
        side_index: usize,
    ) -> Result<Outcome> {
        let project = self.doc.project();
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
                n.id != target_node
                    && !self.node_depends_on(n.id, target_node)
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
            items,
            current: Some(current_side_id),
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        Ok(Outcome::default())
    }

    pub(crate) fn open_material_uses_picker(&mut self, node_id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let node_name = project
            .node(node_id)
            .map_or_else(|| "Material".into(), Node::display_name);
        let mut targets: Vec<(Id, Id, u32)> = Vec::new();
        let mut items: Vec<(Id, String, String)> = Vec::new();
        let bar_map = project.bar_map();

        for lane in &project.lanes {
            for pl in &lane.placements {
                if self.node_depends_on(pl.node, node_id) {
                    let idx = targets.len() as Id;
                    let start_u32 = pl.start_step.max(0) as u32;
                    let (bar, beat, _) = bar_map.step_to_bar_beat_step(u64::from(start_u32));
                    let pl_name = project
                        .node(pl.node)
                        .map_or_else(|| "Node".into(), Node::display_name);
                    targets.push((lane.id, pl.id, start_u32));
                    items.push((
                        idx,
                        format!("{} · {pl_name}", lane.name),
                        format!("Bar {bar}.{beat} · {} stp", pl.length_steps),
                    ));
                }
            }
        }
        for inst in &project.instances {
            let sec_name = project
                .section(inst.section)
                .map_or("Section", |s| s.name.as_str());
            for item in &inst.overrides {
                if let cadence_core::material::Item::Play { lane, placement } = item {
                    if self.node_depends_on(placement.node, node_id) {
                        let idx = targets.len() as Id;
                        let song_step = (i64::from(inst.start_step)
                            + i64::from(placement.start_step))
                        .max(0) as u32;
                        let (bar, beat, _) = bar_map.step_to_bar_beat_step(u64::from(song_step));
                        let lane_name = project.lane(*lane).map_or("Lane", |l| l.name.as_str());
                        let pl_name = project
                            .node(placement.node)
                            .map_or_else(|| "Node".into(), Node::display_name);
                        targets.push((*lane, placement.id, song_step));
                        items.push((
                            idx,
                            format!("{lane_name} · {pl_name} ({sec_name} visit)"),
                            format!("Bar {bar}.{beat} · {} stp", placement.length_steps),
                        ));
                    }
                }
            }
            if let Some(sec) = project.section(inst.section) {
                for item in &sec.items {
                    if let cadence_core::material::Item::Play { lane, placement } = item {
                        if self.node_depends_on(placement.node, node_id) {
                            let idx = targets.len() as Id;
                            let song_step = (i64::from(inst.start_step)
                                + i64::from(placement.start_step))
                            .max(0) as u32;
                            let (bar, beat, _) =
                                bar_map.step_to_bar_beat_step(u64::from(song_step));
                            let lane_name = project.lane(*lane).map_or("Lane", |l| l.name.as_str());
                            let pl_name = project
                                .node(placement.node)
                                .map_or_else(|| "Node".into(), Node::display_name);
                            targets.push((*lane, placement.id, song_step));
                            items.push((
                                idx,
                                format!("{lane_name} · {pl_name} ({sec_name})"),
                                format!("Bar {bar}.{beat} · {} stp", placement.length_steps),
                            ));
                        }
                    }
                }
            }
        }
        if items.is_empty() {
            self.status = format!("'{node_name}' is not placed on Score yet");
            return Ok(Outcome::default());
        }
        self.open_picker(Picker {
            purpose: Purpose::MaterialJumpUse { targets },
            title: format!("USES OF {node_name}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        Ok(Outcome::default())
    }

    pub(super) fn open_cycle_boundary_picker(&mut self) -> Result<Outcome> {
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
        let current = match self.doc.project().timing.launch {
            cadence_core::material::Boundary::Cycle { node } => Some(node),
            _ => None,
        };
        let cursor = current
            .and_then(|cid| items.iter().position(|(id, _, _)| *id == cid))
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::LaunchCycle,
            title: "LAUNCH QUANTIZE · CYCLE NODE".into(),
            items,
            current,
            query: String::new(),
            searching: false,
            cursor,
        });
        Ok(Outcome::default())
    }

    pub(super) fn open_filter_env_source_picker(&mut self, device: Id) -> Result<Outcome> {
        let (_, dev) = self.effect(device).context("Effect missing")?;
        let current_node = match dev.kind {
            cadence_core::mixer::EffectKind::Filter(fp) => fp.env_node_id,
            _ => bail!("Only Filter effects support a rhythmic envelope source"),
        };
        let dev_name = dev.name.clone();
        let bank_count = self.assets.filter_grooves.len();
        let bank_desc = if bank_count == 0 {
            "Built-in bank (empty · neutral pulse)".into()
        } else {
            format!(
                "Built-in bank ({bank_count} groove{}) · P browses",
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
            items,
            current,
            query: String::new(),
            searching: false,
            cursor,
        });
        Ok(Outcome::default())
    }

    pub(super) fn open_graph_route_rack_picker(&mut self, rack: Id) -> Result<Outcome> {
        let r = self.rack(rack).context("Rack missing")?;
        ensure!(
            r.role != RackRole::Return,
            "Return racks always route directly to Master"
        );
        let rack_name = r.name.clone();
        let current_out = r.out.output;
        let targets = cadence_core::mixer::valid_output_targets(&self.doc.project().racks, rack);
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
            items,
            current: Some(current_id),
            query: String::new(),
            searching: false,
            cursor,
        });
        Ok(Outcome::default())
    }

    pub(super) fn open_graph_cable_picker(
        &mut self,
        title: String,
        entries: Vec<(GraphCable, String, String)>,
        delete: bool,
    ) -> Result<Outcome> {
        let mut cables = Vec::with_capacity(entries.len());
        let mut items = Vec::with_capacity(entries.len());
        for (idx, (cable, name, detail)) in entries.into_iter().enumerate() {
            cables.push(cable);
            items.push((idx as Id, name, detail));
        }
        self.open_picker(Picker {
            purpose: if delete {
                Purpose::GraphDeleteCable { cables }
            } else {
                Purpose::GraphEditCable { cables }
            },
            title,
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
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
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::RackAddModule {
                rack,
                zone_id,
                kinds,
            },
            title: format!("ADD MODULE · {zone_name}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => {
                format!("Add module · ↑/↓ select · {digits} or Enter add · Esc cancel")
            }
            None => "Add module · Esc cancel".into(),
        };
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_add_zone_picker(&mut self, rack: Id) -> Result<Outcome> {
        let r = self.rack(rack).context("Rack missing")?;
        let voice = r.voice.as_ref().context("Rack has no voice stage")?;
        let rack_name = r.name.clone();
        let active_zone = voice
            .zones
            .get(self.active_zone_index(voice))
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
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::RackAddZone { rack },
            title: format!("ADD ZONE · {rack_name}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => format!("Add zone · {digits} or Enter choose · / filter · Esc cancel"),
            None => "Add zone · Esc cancel".into(),
        };
        Ok(Outcome::default())
    }

    pub(crate) fn open_rack_zone_preset_picker(
        &mut self,
        rack: Id,
        replace_active: bool,
    ) -> Result<Outcome> {
        let r = self.rack(rack).context("Rack missing")?;
        let voice = r.voice.as_ref().context("Rack has no voice stage")?;
        let title = if replace_active {
            let zname = voice
                .zones
                .get(self.active_zone_index(voice))
                .map_or("Zone", |z| z.name.as_str());
            format!("LOAD PRESET INTO ZONE · {zname}")
        } else {
            format!("ADD ZONE FROM PRESET · {}", r.name)
        };
        let mut entries: Vec<(String, String, String)> = self
            .assets
            .presets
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
        let mut preset_ids = Vec::with_capacity(entries.len());
        let mut items = Vec::with_capacity(entries.len());
        for (idx, (id, name, detail)) in entries.into_iter().enumerate() {
            preset_ids.push(id);
            items.push((idx as Id, name, detail));
        }
        self.open_picker(Picker {
            purpose: Purpose::RackZonePreset {
                rack,
                replace_active,
                preset_ids,
            },
            title,
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = "Choose single-zone preset · / filter · Enter load · Esc cancel".into();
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
            items,
            current,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = format!(
            "Re-patch c{cable_id} from {src_name} (preserves pins & modulations) · Enter choose"
        );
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
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = format!("Patch from {src_name} · select target.port · Enter sets amount");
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
        let mut cables = Vec::new();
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
            let idx = cables.len() as Id;
            cables.push(cid);
            items.push((
                idx,
                format!(
                    "#{cid} {src_name} → {dst_name}.{}",
                    cable.to_port.short_label()
                ),
                detail,
            ));
        }
        ensure!(!cables.is_empty(), "No attached cables found");
        self.open_picker(Picker {
            purpose: Purpose::RackSelectCable {
                rack,
                zone_id,
                cables,
            },
            title: "EDIT PATCH CABLE AMOUNT".into(),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = "Select cable to edit amount · Enter edits · Esc cancel".into();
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
        let mut targets = Vec::with_capacity(all.len());
        let mut items = Vec::with_capacity(all.len());
        for (addr, name, cur) in all {
            let detail = if existing_bindings.contains(&addr) {
                format!("{cur} · [bound]")
            } else {
                cur
            };
            let idx = targets.len() as Id;
            targets.push(addr);
            items.push((idx, name, detail));
        }
        self.open_picker(Picker {
            purpose: Purpose::MacroBindTarget { slot, targets },
            title: format!("BIND TARGET → M{} {mname}", usize::from(slot) + 1),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = format!(
            "Bind parameter to M{} · / fuzzy search · ↑/↓ select · Enter binds · Esc cancel",
            usize::from(slot) + 1
        );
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
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::LinkMenu { actions },
            title,
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => format!("Links · {digits} / Enter choose · / filter · Esc cancel"),
            None => "Links · Esc cancel".into(),
        };
        Ok(Outcome::default())
    }

    pub(crate) fn open_graph_add_picker(&mut self) -> Result<Outcome> {
        let items = vec![
            (
                0,
                "Add Rack Send…".into(),
                "Route a Voice or Bus Rack to a Return Rack (s)".into(),
            ),
            (
                1,
                "Add Modulation…".into(),
                "Connect a Values curve to any Rack, Effect, Out, Macro, or Score target (m)"
                    .into(),
            ),
            (
                2,
                "Add Sidechain Duck…".into(),
                "Trigger gain ducking on a Rack from a Lane (d)".into(),
            ),
        ];
        let choose = quick_digit_choose_hint(items.len());
        self.open_picker(Picker {
            purpose: Purpose::GraphAdd,
            title: "ADD GRAPH CONNECTION".into(),
            items,
            query: String::new(),
            searching: false,
            cursor: 0,
            current: None,
        });
        self.status = format!("Add Graph connection · ↑/↓ select · {choose} choose · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn open_mixer_add_picker(&mut self, rack: RackRef) -> Result<Outcome> {
        let rack_name = self.rack_name(rack).to_string();
        let can_send = match rack {
            RackRef::Master => false,
            RackRef::Rack(rid) => self.rack(rid).is_some_and(|r| r.role != RackRole::Return),
        };
        let mut items: Vec<(Id, String, String)> = vec![(
            0,
            "Add Chain Effect…".into(),
            format!(
                "Add EQ, Filter, Comp, Drive, Delay, Chorus, Reverb, or Limiter on {rack_name}"
            ),
        )];
        if can_send {
            items.push((
                1,
                "Add Rack Send…".into(),
                format!("Route {rack_name} to a Return Rack"),
            ));
        }
        items.push((
            2,
            "Add Sidechain Duck…".into(),
            format!("Configure lane-triggered ducking on {rack_name}"),
        ));
        items.push((
            3,
            "Add Bus / Return Rack…".into(),
            "Create a new Bus or Return Sound Rack".into(),
        ));
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::MixerAdd { rack },
            title: format!("ADD TO MIXER · {rack_name}"),
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => {
                format!("Add to mixer · {digits} / Enter choose · / filter · Esc cancel")
            }
            None => "Add to mixer · Esc cancel".into(),
        };
        Ok(Outcome::default())
    }

    pub(crate) fn open_midi_port_picker(&mut self, is_input: bool) -> Result<Outcome> {
        let (available, connected, title) = if is_input {
            (
                self.capture.midi.in_ports.clone(),
                self.capture.midi.port.clone(),
                "MIDI INPUT PORT",
            )
        } else {
            (
                self.capture.midi.out_ports.clone(),
                self.capture.midi.out_port.clone(),
                "MIDI OUTPUT PORT",
            )
        };
        let mut ports: Vec<Option<String>> = vec![None];
        let mut items: Vec<(Id, String, String)> = vec![(
            0,
            "Off (Disconnected)".into(),
            if is_input {
                "Disable MIDI input device".into()
            } else {
                "Disable MIDI output LED/OLED feedback".into()
            },
        )];
        for (idx, name) in available.into_iter().enumerate() {
            let id = (idx + 1) as Id;
            let detail = if connected.as_deref() == Some(name.as_str()) {
                "Connected".into()
            } else {
                "Available OS MIDI port".into()
            };
            ports.push(Some(name.clone()));
            items.push((id, name, detail));
        }
        let current = ports
            .iter()
            .position(|p| p == &connected)
            .map(|i| i as Id)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::MidiPort { is_input, ports },
            title: title.into(),
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor: current as usize,
        });
        self.status = format!("{title} · ↑/↓ select · Enter connect · / filter · Esc cancel");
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
        let current = if self.capture.midi.custom_profile.is_some() {
            None
        } else {
            MidiProfile::BUILTIN_IDS
                .iter()
                .position(|&id| id == self.config.midi_profile)
                .map(|i| i as Id)
        };
        let cursor = current.unwrap_or(0) as usize;
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::MidiProfile,
            title: "MIDI CONTROLLER PROFILE".into(),
            items,
            current,
            query: String::new(),
            searching: false,
            cursor,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => {
                format!("MIDI Profile · {digits} / Enter choose · / filter · Esc cancel")
            }
            None => "MIDI Profile · Esc cancel".into(),
        };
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
        ensure!(
            !smp.slices.is_empty(),
            "No slice markers yet · use Q → Detect Transients, Equal Grid, or C split first"
        );
        let sample = self
            .loaded_sample_for(rack, zone, module)
            .context("Load a sample before slicing to a Rack kit")?;
        let (crop_start, crop_end) =
            crate::sample_deck::effective_sampler_bounds(smp, sample.frames);
        let region_count =
            cadence_core::dsp::slice_regions(&smp.slices, crop_start, crop_end).len();
        let pad_count = region_count.min(cadence_core::rack::MAX_ZONES);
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
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::SliceToKit { rack, zone, module },
            title: format!("SLICE TO RACK KIT · {} ({pad_count} pads)", sample.name),
            items,
            current: Some(0),
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => format!("Slice to Rack Kit · {digits} / Enter choose · Esc cancel"),
            None => "Slice to Rack Kit · Esc cancel".into(),
        };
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
            .context("Load a sample first (Cmd/Ctrl+B)")?;
        let total = sample.frames;
        let sr = sample.sample_rate.max(8_000);
        let (crop_start, crop_end) = crate::sample_deck::effective_sampler_bounds(smp, total);
        let has_crop = crop_start > 0 || crop_end < total;
        let trim_desc = if has_crop {
            let dur = crate::sample_deck::format_sample_time(crop_end - crop_start, sr);
            format!("Crop ({dur}) → new WAV (Cmd/Ctrl+Z undoes)")
        } else {
            "Set crop bounds in e Edit ([ / ]) first to trim".into()
        };
        let fi_frames = crate::sample_deck::compute_fade_frames_for_cursor(
            crop_start,
            crop_end,
            self.sample_ui.cursor_frame,
            sr,
            None,
            true,
        );
        let fo_frames = crate::sample_deck::compute_fade_frames_for_cursor(
            crop_start,
            crop_end,
            self.sample_ui.cursor_frame,
            sr,
            None,
            false,
        );
        let fi_dur = crate::sample_deck::format_sample_time(fi_frames, sr);
        let fo_dur = crate::sample_deck::format_sample_time(fo_frames, sr);
        let items = vec![
            (0, "Trim Crop → New WAV  [T]".into(), trim_desc),
            (
                1,
                format!(
                    "Normalize Peak ({:.1} dBFS)  [N]",
                    cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS
                ),
                "Stereo-linked peak norm → new WAV".into(),
            ),
            (
                2,
                "Reverse Audio & Slices".into(),
                "Reverse audio, bounds & slices → WAV".into(),
            ),
            (
                3,
                format!("Fade In ({fi_dur})"),
                "Hann fade-in (cursor or default)".into(),
            ),
            (
                4,
                format!("Fade Out ({fo_dur})"),
                "Hann fade-out (cursor or default)".into(),
            ),
        ];
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::SampleEdit { rack, zone, module },
            title: format!(
                "OFFLINE SAMPLE EDIT · {} (new WAV · Cmd/Ctrl+Z undoes)",
                sample.name
            ),
            items,
            current: Some(if has_crop { 0 } else { 1 }),
            query: String::new(),
            searching: false,
            cursor: if has_crop { 0 } else { 1 },
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => format!("Offline Sample Edit · {digits} / Enter apply · Esc cancel"),
            None => "Offline Sample Edit · Esc cancel".into(),
        };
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
            .position(|&m| m == self.config.midi_pad_mode)
            .unwrap_or(0);
        let count = items.len();
        self.open_picker(Picker {
            purpose: Purpose::MidiPadMode,
            title: "PERFORMANCE PAD MODE".into(),
            items,
            current: Some(current as Id),
            query: String::new(),
            searching: false,
            cursor: current,
        });
        self.status = match quick_digit_range(count) {
            Some(digits) => format!("Pad Mode · {digits} / Enter choose · Esc cancel"),
            None => "Pad Mode · Esc cancel".into(),
        };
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
            let mname = self.doc.project().macro_control(slot as u8).map_or_else(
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
        let sec_count = self.doc.project().sections.len().max(8);
        for index in 0..sec_count {
            let label = self.doc.project().sections.get(index).map_or_else(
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
        let lane_count = self.doc.project().lanes.len().max(4);
        for lane_index in 0..lane_count {
            let lane_name = self
                .doc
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
            if let Some(lane) = self.doc.project().lanes.get(lane_index) {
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
            items,
            current: None,
            query: String::new(),
            searching: false,
            cursor: 0,
        });
        self.status = "Add MIDI Mapping · / filter · Enter arms MIDI Learn · Esc cancel".into();
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_output_picker(&mut self) -> Result<Outcome> {
        let mut devices: Vec<Option<String>> = vec![None];
        let mut items: Vec<(Id, String, String)> = Vec::new();
        let detail = match &self.capture.devices.inventory.active_output {
            Some(active) => format!("Follow OS default output (active: {active})"),
            None => "Follow OS default audio output device".into(),
        };
        items.push((0, "System Default".into(), detail));
        for dev in &self.capture.devices.inventory.outputs {
            let idx = devices.len() as Id;
            let mut tags = vec![format!("{} ch", dev.channels)];
            if dev.default_sample_rate > 0 {
                tags.push(crate::devices::format_sample_rate(dev.default_sample_rate));
            }
            if dev.is_default {
                tags.push("OS Default".into());
            }
            if self.capture.devices.inventory.active_output.as_deref() == Some(dev.name.as_str()) {
                tags.push("Active".into());
            }
            devices.push(Some(dev.name.clone()));
            items.push((idx, dev.name.clone(), tags.join(" · ")));
        }
        let current = devices
            .iter()
            .position(|d| d == &self.config.audio_output_device)
            .map(|i| i as Id)
            .unwrap_or(0);
        let title = "AUDIO OUTPUT DEVICE";
        self.open_picker(Picker {
            purpose: Purpose::AudioOutput { devices },
            title: title.into(),
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor: current as usize,
        });
        self.status = format!("{title} · ↑/↓ select · Enter apply · / filter · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_input_picker(&mut self) -> Result<Outcome> {
        let mut devices: Vec<Option<String>> = vec![None];
        let mut items: Vec<(Id, String, String)> = vec![(
            0,
            "None".into(),
            "Disable audio input (no OS microphone stream opened)".into(),
        )];
        for dev in &self.capture.devices.inventory.inputs {
            let idx = devices.len() as Id;
            let mut tags = vec![format!("{} ch", dev.channels)];
            if dev.default_sample_rate > 0 {
                tags.push(crate::devices::format_sample_rate(dev.default_sample_rate));
            }
            if dev.is_default {
                tags.push("OS Default".into());
            }
            devices.push(Some(dev.name.clone()));
            items.push((idx, dev.name.clone(), tags.join(" · ")));
        }
        let current = devices
            .iter()
            .position(|d| d == &self.config.audio_input_device)
            .map(|i| i as Id)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::AudioInput { devices },
            title: "AUDIO INPUT DEVICE".into(),
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor: current as usize,
        });
        self.status = "AUDIO INPUT DEVICE · ↑/↓ select · Enter save · / filter · Esc cancel".into();
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_sample_rate_picker(&mut self) -> Result<Outcome> {
        let mut rates: Vec<Option<u32>> = vec![None];
        let active_sr = self.capture.devices.inventory.active_sample_rate;
        let auto_detail = if active_sr > 0 {
            format!(
                "Use hardware device default (active: {})",
                crate::devices::format_sample_rate(active_sr)
            )
        } else {
            "Use hardware device default sample rate".into()
        };
        let mut items: Vec<(Id, String, String)> = vec![(0, "Auto (Device)".into(), auto_detail)];
        for sr in self.available_sample_rates() {
            let idx = rates.len() as Id;
            let detail = if active_sr == sr {
                format!("{sr} Hz · Active")
            } else {
                format!("{sr} Hz")
            };
            rates.push(Some(sr));
            items.push((idx, crate::devices::format_sample_rate(sr), detail));
        }
        let current = rates
            .iter()
            .position(|r| *r == self.config.audio_sample_rate)
            .map(|i| i as Id)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::AudioSampleRate { rates },
            title: "AUDIO SAMPLE RATE".into(),
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor: current as usize,
        });
        self.status = "AUDIO SAMPLE RATE · ↑/↓ select · Enter apply · / filter · Esc cancel".into();
        Ok(Outcome::default())
    }

    pub(crate) fn open_audio_buffer_size_picker(&mut self) -> Result<Outcome> {
        let sr = self.effective_audio_sample_rate(0);
        let auto_fr = cadence_core::runtime::default_auto_buffer_frames(sr);
        let mut sizes: Vec<Option<u32>> = vec![None];
        let mut items: Vec<(Id, String, String)> = vec![(
            0,
            crate::devices::auto_buffer_label().into(),
            format!(
                "Default: {} at {}",
                crate::devices::format_buffer_latency(auto_fr, sr),
                crate::devices::format_sample_rate(sr)
            ),
        )];
        for frames in self.available_buffer_sizes() {
            let idx = sizes.len() as Id;
            let note = match frames {
                0..=128 => "Ultra-low latency · higher CPU sensitivity",
                129..=256 => "Low latency · responsive live performance",
                257..=512 => "Balanced studio latency & headroom",
                _ => "High safety headroom · prevents xruns",
            };
            sizes.push(Some(frames));
            items.push((
                idx,
                crate::devices::format_buffer_latency(frames, sr),
                note.into(),
            ));
        }
        let current = sizes
            .iter()
            .position(|s| *s == self.config.audio_buffer_size)
            .map(|i| i as Id)
            .unwrap_or(0);
        self.open_picker(Picker {
            purpose: Purpose::AudioBufferSize { sizes },
            title: "AUDIO BUFFER SIZE".into(),
            items,
            current: Some(current),
            query: String::new(),
            searching: false,
            cursor: current as usize,
        });
        self.status = "AUDIO BUFFER SIZE · ↑/↓ select · Enter apply · / filter · Esc cancel".into();
        Ok(Outcome::default())
    }

    pub(super) fn edit_graph_cable(&mut self, cable: GraphCable) -> Result<Outcome> {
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
                self.view_state.macro_cursor = usize::from(index);
                self.view_state.macro_binding_cursor = Some(binding);
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
                Ok(Outcome::default())
            }
            GraphCable::Duck(id) => self.begin_workflow(WorkflowKind::EditDuck(id)),
            GraphCable::BusRoute { rack, .. } => self.open_graph_route_rack_picker(rack),
            GraphCable::FilterEnv { device, .. } => {
                self.open_effect(device)?;
                if let Some(pos) = self.control_descriptors().iter().position(
                    |c| matches!(c.target, ControlTarget::FilterEnvSource(d) if d == device),
                ) {
                    self.workspace.set_control_cursor(pos);
                }
                Ok(Outcome::default())
            }
        }
    }

    fn open_picker(&mut self, picker: Picker) {
        self.input.count = None;
        self.help_ui.picker_scroll_offset = None;
        self.overlays.open_picker(Box::new(picker));
    }

    pub fn picker_searching(&self) -> bool {
        self.overlays.picker().is_some_and(|p| p.searching)
    }

    pub fn picker_query(&self) -> &str {
        self.overlays.picker().map_or("", |p| p.query.as_str())
    }

    pub(crate) fn picker_visible_count(&self) -> usize {
        self.overlays.picker().map_or(0, |p| p.visible().len())
    }

    pub(crate) fn picker_supports_audition(&self) -> bool {
        self.overlays
            .picker()
            .is_some_and(|p| p.purpose.supports_audition())
    }

    pub fn picker_view(&self) -> Option<PickerView> {
        let picker = self.overlays.picker()?;
        let visible = picker.visible();
        Some(PickerView {
            title: picker.title.clone(),
            items: visible
                .iter()
                .map(|(id, name, detail)| {
                    (name.clone(), detail.clone(), Some(*id) == picker.current)
                })
                .collect(),
            cursor: picker.cursor.min(visible.len().saturating_sub(1)),
            scroll_offset: self.help_ui.picker_scroll_offset,
            filter: (picker.searching || !picker.query.is_empty()).then(|| picker.query.clone()),
            searching: picker.searching,
            audition: picker.purpose.supports_audition(),
        })
    }

    pub(super) fn handle_picker(&mut self, key: KeyEvent) -> Result<Outcome> {
        self.help_ui.picker_scroll_offset = None;
        let Some(picker) = self.overlays.picker_mut() else {
            self.close_modal();
            return Ok(Outcome::default());
        };
        if key.modifiers.contains(KeyModifiers::ALT) {
            return Ok(Outcome::default());
        }
        let count = picker.visible().len();
        if picker.searching {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code != KeyCode::Char('u') {
                return Ok(Outcome::default());
            }
            match key.code {
                KeyCode::Esc => {
                    picker.searching = false;
                    picker.query.clear();
                    picker.cursor = 0;
                }
                KeyCode::Enter | KeyCode::Tab => {
                    picker.searching = false;
                    picker.cursor = picker.cursor.min(count.saturating_sub(1));
                }
                KeyCode::Backspace => {
                    picker.query.pop();
                    picker.cursor = 0;
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    picker.query.clear();
                    picker.cursor = 0;
                }
                KeyCode::Down => picker.cursor = (picker.cursor + 1).min(count.saturating_sub(1)),
                KeyCode::Up => picker.cursor = picker.cursor.saturating_sub(1),
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && picker.query.len() < 64 =>
                {
                    picker.query.push(c);
                    picker.cursor = 0;
                }
                _ => {}
            }
            return Ok(Outcome::default());
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Outcome::default());
        }
        match key.code {
            KeyCode::Esc => {
                if !picker.query.is_empty() {
                    picker.query.clear();
                    picker.cursor = 0;
                    return Ok(Outcome::default());
                }
                let cancel_msg = self
                    .overlays
                    .picker()
                    .map_or("Cancelled", |p| p.purpose.cancel_message());
                self.close_modal();
                let out = if self.is_any_auditioning() {
                    self.stop_audition()?
                } else {
                    Outcome::default()
                };
                self.status = cancel_msg.into();
                return Ok(out);
            }
            KeyCode::Char('/') => picker.searching = true,
            KeyCode::Down => picker.cursor = (picker.cursor + 1).min(count.saturating_sub(1)),
            KeyCode::Up => picker.cursor = picker.cursor.saturating_sub(1),
            KeyCode::Home => picker.cursor = 0,
            KeyCode::End => picker.cursor = count.saturating_sub(1),
            KeyCode::PageUp => picker.cursor = picker.cursor.saturating_sub(6),
            KeyCode::PageDown => picker.cursor = (picker.cursor + 6).min(count.saturating_sub(1)),
            KeyCode::Char(c @ '1'..='9') => {
                return self.choose_picked(Some(c as usize - '1' as usize))
            }
            KeyCode::Char('0') => return self.choose_picked(Some(9)),
            KeyCode::Enter => return self.choose_picked(None),
            KeyCode::Char('A') => {
                let Some(picker) = self.overlays.picker() else {
                    return Ok(Outcome::default());
                };
                if !picker.purpose.supports_audition() {
                    return Ok(Outcome::default());
                }
                let Some(chosen_id) = picker.visible().get(picker.cursor).map(|e| e.0) else {
                    return Ok(Outcome::default());
                };
                match picker.purpose {
                    Purpose::Replace {
                        what: Replace::Node,
                        ..
                    } => return self.start_audition(chosen_id, None),
                    Purpose::Replace {
                        placement,
                        what: Replace::Rack,
                    } => {
                        let node = self
                            .placement(placement)
                            .map(|(_, p)| p.node)
                            .context("Placement node missing")?;
                        return self.start_audition_on(node, chosen_id, None);
                    }
                    Purpose::ReplaceLaneRack { lane } => {
                        let node = self
                            .selected_placement
                            .and_then(|pid| self.placement(pid))
                            .filter(|(l, _)| l.id == lane)
                            .map(|(_, p)| p.node)
                            .or_else(|| {
                                self.lane(lane).and_then(|l| {
                                    l.placements
                                        .first()
                                        .map(|p| p.node)
                                        .or_else(|| l.launch.first().map(|e| e.node))
                                })
                            });
                        if let Some(node) = node {
                            return self.start_audition_on(node, chosen_id, None);
                        }
                    }
                    Purpose::BankAddLaunchable { lane } => {
                        if chosen_id != 0 {
                            if let Some(rack) = self.lane(lane).map(|l| l.rack) {
                                return self.start_audition_on(chosen_id, rack, None);
                            }
                        }
                    }
                    Purpose::LaunchCycle | Purpose::FilterEnvSource { .. } => {
                        if chosen_id != 0
                            && self
                                .doc
                                .project()
                                .node_type(chosen_id)
                                .is_ok_and(|t| t == NodeType::Notes)
                        {
                            return self.start_audition(chosen_id, None);
                        }
                    }
                    Purpose::PlacementContext { .. }
                    | Purpose::PinSectionValue { .. }
                    | Purpose::PinInstanceValue { .. }
                    | Purpose::SectionConductorSlot { .. }
                    | Purpose::GraphRouteRack { .. }
                    | Purpose::GraphEditCable { .. }
                    | Purpose::GraphDeleteCable { .. }
                    | Purpose::RackAddModule { .. }
                    | Purpose::RackAddZone { .. }
                    | Purpose::RackZonePreset { .. }
                    | Purpose::RackConnectCable { .. }
                    | Purpose::RackRepatchCable { .. }
                    | Purpose::RackSelectCable { .. }
                    | Purpose::MacroBindTarget { .. }
                    | Purpose::LinkMenu { .. }
                    | Purpose::MixerAdd { .. }
                    | Purpose::GraphAdd
                    | Purpose::MidiPort { .. }
                    | Purpose::MidiProfile
                    | Purpose::MidiPadMode
                    | Purpose::MidiAddMapping { .. }
                    | Purpose::AudioOutput { .. }
                    | Purpose::AudioInput { .. }
                    | Purpose::AudioSampleRate { .. }
                    | Purpose::AudioBufferSize { .. }
                    | Purpose::SliceToKit { .. }
                    | Purpose::SampleEdit { .. }
                    | Purpose::MoveEffectToRack { .. }
                    | Purpose::MaterialAddStage { .. }
                    | Purpose::MaterialSwapSideInput { .. }
                    | Purpose::MaterialJumpUse { .. } => {}
                    Purpose::PlaceExistingOnLane { .. } => {
                        if chosen_id != 0 {
                            return self.start_audition(chosen_id, None);
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(Outcome::default())
    }

    pub(crate) fn choose_picked(&mut self, index: Option<usize>) -> Result<Outcome> {
        let chosen = {
            let Some(picker) = self.overlays.picker() else {
                return Ok(Outcome::default());
            };
            let visible = picker.visible();
            let target_idx = index.unwrap_or(picker.cursor);
            match visible.get(target_idx) {
                Some((id, _, _)) => *id,
                None => {
                    if let Some(digit_idx) = index {
                        let n = digit_idx + 1;
                        self.status = if visible.is_empty() {
                            "No matching choices · Esc clears filter".into()
                        } else {
                            format!("Choice {n} out of range (1..={})", visible.len())
                        };
                    } else {
                        self.status = "No matching choices · Esc clears filter".into();
                    }
                    return Ok(Outcome::default());
                }
            }
        };
        let picker = self.overlays.take_picker().context("No picker")?;
        let mut out = if self.is_any_auditioning() {
            self.stop_audition()?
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
                self.apply_update_placement(crate::apply::UpdatePlacementSpec {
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
            Purpose::PinSectionValue { section, targets } => {
                let address = *targets
                    .get(chosen as usize)
                    .context("Target parameter missing")?;
                self.begin_section_value_input(section, address, String::new())?
            }
            Purpose::PinInstanceValue { instance, targets } => {
                let address = *targets
                    .get(chosen as usize)
                    .context("Target parameter missing")?;
                self.begin_instance_value_input(instance, address, String::new())?
            }
            Purpose::SectionConductorSlot { slot, sections } => {
                let section = *sections
                    .get(chosen as usize)
                    .context("Section choice missing")?;
                self.begin_param_value_input(ParamRef::Section { section, slot }, String::new())?
            }
            Purpose::BankAddLaunchable { lane } => {
                if chosen == 0 {
                    let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
                    let name = crate::unique_name_in(
                        &format!("{lane_name} clip"),
                        self.doc.project().nodes.iter().filter_map(Node::name_str),
                    );
                    let steps = self.doc.project().time_signature_at(0).steps_per_bar();
                    let ids = self.doc.fresh_ids(1)?;
                    let node_id = ids[0];
                    let res = self.commit(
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
                    )?;
                    self.selected_node = Some(node_id);
                    if let Some(lane_idx) =
                        self.doc.project().lanes.iter().position(|l| l.id == lane)
                    {
                        self.view_state.bank_lane_idx = lane_idx;
                        if let Some(slot_idx) = self.doc.project().lanes[lane_idx]
                            .launch
                            .iter()
                            .position(|e| e.node == node_id)
                        {
                            self.view_state.bank_launch_idx = slot_idx;
                        }
                    }
                    self.sync_bank_part_selection();
                    res
                } else {
                    let res = self.add_launchable(lane, Launchable::new(chosen))?;
                    if let Some(lane_idx) =
                        self.doc.project().lanes.iter().position(|l| l.id == lane)
                    {
                        self.view_state.bank_lane_idx = lane_idx;
                        if let Some(slot_idx) = self.doc.project().lanes[lane_idx]
                            .launch
                            .iter()
                            .position(|e| e.node == chosen)
                        {
                            self.view_state.bank_launch_idx = slot_idx;
                        }
                    }
                    self.sync_bank_part_selection();
                    res
                }
            }
            Purpose::LaunchCycle => {
                self.set_launch_boundary(cadence_core::material::Boundary::Cycle { node: chosen })?
            }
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
                self.apply_set_rack_output(rack, output)?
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
                self.apply_rack_add_module(rack, zone_id, kind, None)?
            }
            Purpose::RackAddZone { rack } => match chosen {
                0 => {
                    self.add_rack_zone_template(rack, crate::zones::AddZoneTemplate::BlankSampler)?
                }
                1 => self.add_rack_zone_template(rack, crate::zones::AddZoneTemplate::SynthPad)?,
                2 => {
                    self.add_rack_zone_template(rack, crate::zones::AddZoneTemplate::BlankModular)?
                }
                3 => self.begin_sample_browser(browser::BrowserTarget::AddZone { rack })?,
                4 => self.open_rack_zone_preset_picker(rack, false)?,
                5 => self.open_rack_zone_preset_picker(rack, true)?,
                6 => self.begin_workflow(WorkflowKind::ZoneImportFolder(rack))?,
                7 => {
                    self.add_rack_zone_template(rack, crate::zones::AddZoneTemplate::BlankSynthKit)?
                }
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
                    self.apply_zone_load_preset(Some(rack), &preset_id)?
                } else {
                    self.add_rack_zone_from_preset(rack, &preset_id)?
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
                self.apply_rack_repatch_cable(rack, zone_id, cable_id, to_module, to_port)?
            }
            Purpose::RackSelectCable {
                rack,
                zone_id,
                cables,
            } => {
                let cid = *cables
                    .get(chosen as usize)
                    .context("Cable choice missing")?;
                self.rack_ui_mut().patchbay_cable_id = Some(cid);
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
                let res = self.apply_bind_macro(slot, target, 0.0, 1.0)?;
                self.view_state.macro_cursor = usize::from(slot);
                self.view_state.macro_binding_cursor = self
                    .project()
                    .macro_control(slot)
                    .and_then(|m| m.bindings.iter().position(|b| b.target == target));
                res
            }
            Purpose::LinkMenu { actions } => {
                let action = actions
                    .get(chosen as usize)
                    .cloned()
                    .context("Link menu choice missing")?;
                self.execute_link_menu_action(action)?
            }
            Purpose::GraphAdd => match chosen {
                0 => self.begin_workflow(WorkflowKind::Send)?,
                1 => self.begin_workflow(WorkflowKind::Modulation)?,
                2 => self.begin_workflow(WorkflowKind::Duck)?,
                _ => Outcome::default(),
            },
            Purpose::MixerAdd { rack } => {
                let mut ctx = self.workflow_context();
                ctx.rack = Some(rack);
                match chosen {
                    0 => self.begin_workflow_with_context(WorkflowKind::Effect, ctx)?,
                    1 => self.begin_workflow_with_context(WorkflowKind::Send, ctx)?,
                    2 => self.begin_workflow_with_context(WorkflowKind::Duck, ctx)?,
                    3 => self.begin_workflow_with_context(WorkflowKind::BusRack, ctx)?,
                    _ => Outcome::default(),
                }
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
                self.set_audio_output_choice(dev)
            }
            Purpose::AudioInput { devices } => {
                let dev = devices
                    .get(chosen as usize)
                    .cloned()
                    .context("Audio input choice missing")?;
                self.set_audio_input_choice(dev)
            }
            Purpose::AudioSampleRate { rates } => {
                let rate = *rates
                    .get(chosen as usize)
                    .context("Audio sample rate choice missing")?;
                self.set_audio_sample_rate_choice(rate)
            }
            Purpose::AudioBufferSize { sizes } => {
                let size = *sizes
                    .get(chosen as usize)
                    .context("Audio buffer size choice missing")?;
                self.set_audio_buffer_size_choice(size)
            }
            Purpose::SliceToKit { rack, zone, module } => match chosen {
                0 => {
                    self.apply_slice_to_rack_kit(rack, zone, module, false, true, Some(1), None)?
                }
                1 => {
                    self.apply_slice_to_rack_kit(rack, zone, module, false, false, Some(1), None)?
                }
                2 => {
                    self.apply_slice_to_rack_kit(rack, zone, module, true, false, Some(1), None)?
                }
                _ => Outcome::default(),
            },
            Purpose::SampleEdit { rack, zone, module } => {
                let edit = match chosen {
                    0 => Some(SampleEditOp::Trim),
                    1 => Some(SampleEditOp::Normalize {
                        target_dbfs: cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS,
                    }),
                    2 => Some(SampleEditOp::Reverse),
                    3 => Some(SampleEditOp::FadeIn { duration_ms: None }),
                    4 => Some(SampleEditOp::FadeOut { duration_ms: None }),
                    _ => None,
                };
                match edit {
                    Some(edit) => self.apply_process_sample(rack, zone, module, edit)?,
                    None => Outcome::default(),
                }
            }
            Purpose::MoveEffectToRack { device_id } => {
                let target = if chosen == 0 {
                    RackRef::Master
                } else {
                    RackRef::Rack(chosen)
                };
                let position = self.rack_chain(target).len();
                let (owner, _) = self
                    .doc
                    .project()
                    .device(device_id)
                    .context("Effect device missing")?;
                if owner == target {
                    self.status = "Effect already on that rack".into();
                    Outcome::default()
                } else {
                    let res = self.apply_move_effect(device_id, target, position)?;
                    self.set_selected_rack(target);
                    if matches!(self.detail, Detail::Effect(id) if id == device_id) {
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
                let prev_max = self.doc.project().max_id();
                let out = self.apply_create_node(Some(name.clone()), body)?;
                if let Some(new_id) = self
                    .doc
                    .project()
                    .nodes
                    .iter()
                    .rev()
                    .find(|n| n.id > prev_max)
                    .map(|n| n.id)
                {
                    self.select_material_stage_in_tile(tile, new_id, None, true)?;
                    self.status = format!("Added stage {name}");
                }
                out
            }
            Purpose::MaterialSwapSideInput {
                tile,
                target_node,
                side_index,
            } => {
                let mut node = self
                    .doc
                    .project()
                    .node(target_node)
                    .cloned()
                    .context("Stage node missing")?;
                let new_name = self
                    .doc
                    .project()
                    .node(chosen)
                    .map_or_else(|| "Node".into(), Node::display_name);
                if let cadence_core::material::NodeBody::Apply { ref mut side, .. } = node.body {
                    let slot = side.get_mut(side_index).context("Side input missing")?;
                    *slot = chosen;
                }
                let label = format!("Swapped side input on {} → {new_name}", node.display_name());
                let out = self.commit(vec![Edit::PutNode { node }], label)?;
                self.select_material_stage_in_tile(tile, target_node, None, false)?;
                out
            }
            Purpose::MaterialJumpUse { targets } => {
                let &(lane_id, placement_id, start_step) = targets
                    .get(chosen as usize)
                    .context("Placement target missing")?;
                if let Some(arr_tile) = self.workspace.layout.find_kind(DeckKind::Arrange) {
                    self.workspace.layout.set_focus(arr_tile);
                }
                self.select_arrange_placement(lane_id, placement_id, start_step);
                self.sync_view();
                self.status = format!("Jumped to placement at step {}", start_step + 1);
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
    fn quick_digit_range_and_choose_hint_track_visible_count() {
        assert_eq!(quick_digit_range(0), None);
        assert_eq!(quick_digit_range(1).as_deref(), Some("1"));
        assert_eq!(quick_digit_range(5).as_deref(), Some("1–5"));
        assert_eq!(quick_digit_range(9).as_deref(), Some("1–9"));
        assert_eq!(quick_digit_range(10).as_deref(), Some("1–9, 0"));
        assert_eq!(quick_digit_range(14).as_deref(), Some("1–9, 0"));

        assert_eq!(quick_digit_choose_hint(0), "Enter");
        assert_eq!(quick_digit_choose_hint(1), "1/Enter");
        assert_eq!(quick_digit_choose_hint(5), "1–5/Enter");
        assert_eq!(quick_digit_choose_hint(9), "1–9/Enter");
        assert_eq!(quick_digit_choose_hint(10), "1–9, 0/Enter");
    }
}
