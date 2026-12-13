//! Pickers: a list over the working deck that filters as you type after `/`,
//! chooses with a digit or Enter, and auditions with `A`.
use super::links::LinkMenuAction;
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

use crate::preferences::{InputEdit, OutputEdit};
use crate::zones::AddZoneTemplate;
use cadence_core::midi_map::{MidiPadMode, MidiTarget};

use crate::devices::DeviceChoice;

/// The item owns its typed payload through filtering, scrolling and activation.
pub(in crate::controller) enum Pick {
    Author(Box<SongOp>),
    WorkflowKind(WorkflowKind),
    FileHub(FileHubTarget),
    Device(DeviceChoice),
    Pin(ScorePin),
    Parameter(ParamRef),
    Workflow(RackRef, WorkflowKind),
    Launch(Id, Option<Id>),
    Place(Id, u32, Option<Id>),
    ReplaceNode(Id, Id),
    ReplaceRack {
        lane: Id,
        rack: Id,
        placement: Option<Id>,
    },
    MoveEffect(Id, RackRef),
    FilterSource(Id, Option<Id>),
    Cycle(Id),
    Link(LinkMenuAction),
    GraphCable {
        cable: GraphCable,
        delete: bool,
    },
    ZoneTemplate(Id, AddZoneTemplate),
    ZoneSample(Id),
    PresetBrowser {
        rack: Id,
        zone: Option<u16>,
    },
    ZonePreset {
        rack: Id,
        zone: Option<u16>,
        id: String,
    },
    Patch {
        rack: Id,
        zone: u16,
        from: u16,
        to: u16,
        port: InPort,
    },
    Repatch {
        rack: Id,
        zone: u16,
        cable: u16,
        to: u16,
        port: InPort,
    },
    Cable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    Stage {
        tile: TileId,
        name: String,
        body: Box<NodeBody>,
    },
    Side {
        tile: TileId,
        node: Id,
        slot: usize,
        expected: Id,
        with: Id,
    },
    Use {
        lane: Id,
        placement: Id,
        step: u32,
    },
}

impl Pick {
    fn action(action: impl Into<SongOp>) -> Self {
        Self::Author(Box::new(action.into()))
    }

    fn audition(
        &self,
        project: &Project,
        workspace: &workspace::Workspace,
    ) -> Option<AuditionRequest> {
        let (node, rack) = match *self {
            Self::ReplaceNode(_, node)
            | Self::Cycle(node)
            | Self::FilterSource(_, Some(node))
            | Self::Place(_, _, Some(node)) => (node, None),
            Self::ReplaceRack {
                lane,
                rack,
                placement,
            } => {
                let node = if let Some(id) = placement {
                    project.any_placement(id)?.1.node
                } else {
                    workspace.lane_representative_chain(project, lane)?.1
                };
                (node, Some(rack))
            }
            Self::Launch(lane, Some(node)) => (node, Some(project.lane(lane)?.rack)),
            _ => return None,
        };
        if project.node_type(node).ok()? != NodeType::Notes
            || rack.is_some_and(|rack| project.voice_rack(rack).is_none())
        {
            return None;
        }
        Some(AuditionRequest::Picker { node, rack })
    }
}

struct Item {
    choice: Pick,
    name: String,
    detail: String,
    current: bool,
}

type Row<T> = (T, String, String);

pub(crate) struct Picker {
    title: String,
    cancel: &'static str,
    list: FilterPicker<Item>,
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
    pub hints: Vec<(String, String)>,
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
    pub(super) fn present(mut self, overlays: &mut OverlayStack) -> String {
        self.list.clamp_cursor(self.list.entries.len());
        let message = self.choice_status();
        overlays.open_picker(Box::new(self));
        message
    }

    pub(super) fn material_add_stage_picker(
        project: &Project,
        workspace: &workspace::Workspace,
        overlays: &mut OverlayStack,
        tile: TileId,
        anchor_node: Id,
    ) -> Result<String> {
        use cadence_core::material::{ArpMode, NodeBody, NodeType, TransformOp, ValueUnit};

        workspace
            .layout()
            .deck(tile)
            .context("Material Rack closed")?
            .state
            .material
            .edit_scope
            .ensure_stage_editable()?;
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
        Ok(Picker::choices(
            format!("ADD STAGE AFTER {anchor_name}"),
            "No stage added",
            choices,
            None,
            |(name, body)| Pick::Stage {
                tile,
                name,
                body: Box::new(body),
            },
        )
        .present(overlays))
    }

    pub(super) fn material_side_input_picker(
        project: &Project,
        workspace: &workspace::Workspace,
        overlays: &mut OverlayStack,
        tile: TileId,
        target_node: Id,
        side_index: usize,
    ) -> Result<String> {
        workspace
            .layout()
            .deck(tile)
            .context("Material Rack closed")?
            .state
            .material
            .edit_scope
            .ensure_stage_editable()?;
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
                    format!(
                        "{} · {} stp",
                        n.body.summary(),
                        project.editor_period(n.id).unwrap_or_default()
                    ),
                )
            })
            .collect();
        ensure!(!items.is_empty(), "No compatible nodes available");
        Ok(Picker::choices(
            format!("SWAP {role_label} ON {}", target.display_name()),
            "Side input unchanged",
            items,
            Some(&current_side_id),
            |with| Pick::Side {
                tile,
                node: target_node,
                slot: side_index,
                expected: current_side_id,
                with,
            },
        )
        .present(overlays))
    }

    pub(super) fn material_uses_picker(
        project: &Project,
        overlays: &mut OverlayStack,
        node_id: Id,
    ) -> Result<String> {
        let node_name = project
            .node(node_id)
            .map_or_else(|| "Material".into(), Node::display_name);
        let mut rows = Vec::new();
        let bar_map = project.bar_map();

        for at in workspace::Workspace::material_uses(project, node_id) {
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
            return Ok(format!("'{node_name}' is not placed on Score yet"));
        }
        Ok(Picker::choices(
            format!("USES OF {node_name}"),
            "Stayed on current placement",
            rows,
            None,
            |(lane, placement, step)| Pick::Use {
                lane,
                placement,
                step,
            },
        )
        .present(overlays))
    }

    fn choices<T: PartialEq>(
        title: impl Into<String>,
        cancel: &'static str,
        rows: impl IntoIterator<Item = Row<T>>,
        selected: Option<&T>,
        choice: impl Fn(T) -> Pick,
    ) -> Self {
        let items = rows
            .into_iter()
            .map(|(value, name, detail)| {
                let current = selected == Some(&value);
                Item {
                    choice: choice(value),
                    name,
                    detail,
                    current,
                }
            })
            .collect::<Vec<_>>();
        let cursor = items
            .iter()
            .position(|item| item.current)
            .unwrap_or_default();
        Self {
            title: title.into(),
            cancel,
            list: FilterPicker::new(items, cursor),
        }
    }

    pub(super) fn links(title: String, entries: Vec<(LinkMenuAction, String, String)>) -> Self {
        let items = entries
            .into_iter()
            .map(|(action, label, detail)| (Pick::Link(action), label, detail));
        Self::actions(title, "Links unchanged", items)
    }

    fn actions(
        title: impl Into<String>,
        cancel: &'static str,
        rows: impl IntoIterator<Item = Row<Pick>>,
    ) -> Self {
        let items = rows
            .into_iter()
            .map(|(choice, name, detail)| Item {
                choice,
                name,
                detail,
                current: false,
            })
            .collect();
        Self {
            title: title.into(),
            cancel,
            list: FilterPicker::new(items, 0),
        }
    }

    fn matches(item: &Item, query: &str) -> bool {
        query.is_empty() || matches_query(query, &item.name)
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

    fn visible(&self) -> impl Iterator<Item = &Item> {
        let query = self.list.query.trim();
        self.list
            .entries
            .iter()
            .filter(move |item| Self::matches(item, query))
    }

    pub(crate) fn audition(
        &self,
        project: &Project,
        workspace: &workspace::Workspace,
    ) -> Option<AuditionRequest> {
        if self.searching() {
            return None;
        }
        self.list
            .selected(Self::matches)?
            .choice
            .audition(project, workspace)
    }

    pub(crate) fn view(&self, project: &Project, workspace: &workspace::Workspace) -> PickerView {
        PickerView {
            title: self.title.clone(),
            items: self
                .visible()
                .map(|item| (item.name.clone(), item.detail.clone(), item.current))
                .collect(),
            cursor: self.list.cursor,
            scroll_offset: self.list.scroll_offset,
            filter: (self.searching() || !self.list.query.is_empty())
                .then(|| self.list.query.clone()),
            searching: self.searching(),
            audition: self.audition(project, workspace).is_some(),
            hints: Vec::new(),
        }
    }
}

impl crate::Editor {
    /// Items for a replace picker. Nodes are listed by their relation to `current`:
    /// the current one, then what derives from it, then what it is made of, then the rest.
    fn replace_picker_items(
        project: &Project,
        what: Replacement,
        current: Id,
    ) -> Vec<(Id, String, String)> {
        match what {
            Replacement::Node => {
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
            Replacement::Rack => project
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

    pub(in crate::controller) fn open_replace(
        &mut self,
        doc: &Document,
        placement: Id,
        what: Replacement,
    ) -> Result<String> {
        let project = doc.project();
        let block = self
            .workspace()
            .arrange()
            .block(project, placement)
            .context("Placement missing")?;
        let p = block
            .as_play()
            .context("Silence has no material to replace")?;
        let lane = project.lane(block.lane).context("Lane missing")?;
        let bar = project
            .bar_map()
            .bar_at_step(block.start_step().max(0) as u64)
            .bar
            + 1;
        let (verb, current) = match what {
            Replacement::Node => ("NODE", p.node),
            Replacement::Rack => ("SOUND", lane.rack),
        };
        let title = format!("REPLACE {verb} · {} · bar {bar}", lane.name);
        Ok(self.open_picker(Picker::choices(
            title,
            "Nothing replaced",
            Self::replace_picker_items(project, what, current),
            Some(&current),
            |with| match what {
                Replacement::Node => Pick::ReplaceNode(placement, with),
                Replacement::Rack => Pick::ReplaceRack {
                    lane: lane.id,
                    rack: with,
                    placement: Some(placement),
                },
            },
        )))
    }

    pub(in crate::controller) fn open_replace_lane_rack(
        &mut self,
        doc: &Document,
        id: Id,
    ) -> Result<String> {
        let project = doc.project();
        let lane = project.lane(id).context("Lane missing")?;
        let items = Self::replace_picker_items(project, Replacement::Rack, lane.rack);
        Ok(self.open_picker(Picker::choices(
            format!("REBIND SOUND · {}", lane.name),
            "Nothing replaced",
            items,
            Some(&lane.rack),
            |rack| Pick::ReplaceRack {
                lane: id,
                rack,
                placement: None,
            },
        )))
    }

    pub(in crate::controller) fn open_placement_context_picker(
        &mut self,
        doc: &Document,
        placement: Id,
    ) -> Result<String> {
        let project = doc.project();
        let block = self
            .workspace()
            .arrange()
            .block(project, placement)
            .context("Placement missing")?;
        let current_mode = block
            .as_play()
            .context("Select a playable placement")?
            .context;
        let lane_name = &project.lane(block.lane).context("Lane missing")?.name;
        let rows = crate::controls::context_mode_candidates(project, block.home)
            .into_iter()
            .map(|mode| {
                let label = doc.format_context_mode(mode);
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
        Ok(self.open_picker(Picker::choices(
            format!("PLACEMENT CONTEXT · {lane_name}"),
            "Placement context unchanged",
            rows,
            Some(&current_mode),
            |context| {
                Pick::action(ScoreEdit::UpdatePlacement {
                    placement,
                    node: None,
                    start_step: None,
                    length_steps: None,
                    phase: None,
                    offset_steps: None,
                    context: Some(context),
                    voice: None,
                })
            },
        )))
    }

    pub(in crate::controller) fn open_pin_value_picker(
        &mut self,
        params: Parameters<'_>,
        scope: PinScope,
    ) -> Result<String> {
        let project = params.project();
        let label = scope.label(project)?;
        let existing = scope.values(project)?;
        let all = params.all_bindable_macro_targets();
        ensure!(
            !all.is_empty(),
            "No parameters available to pin in this project yet"
        );
        let rows = all.into_iter().map(|(addr, name, cur)| {
            let detail = match existing.iter().find(|(a, _)| *a == addr) {
                Some((_, v)) => format!("{} · [pinned]", params.format_param(addr, *v)),
                None => cur,
            };
            (addr, name, detail)
        });
        Ok(self.open_picker(Picker::choices(
            format!("PIN VALUE ON {} · {label}", scope.kind()),
            "No value pinned",
            rows,
            None,
            |address| Pick::Pin(ScorePin { scope, address }),
        )))
    }

    pub(in crate::controller) fn open_section_conductor_slot_picker(
        &mut self,
        doc: &Document,
        slot: ConductorSlotParam,
    ) -> Result<SectionConductorStart> {
        let sections = &doc.project().sections;
        ensure!(
            !sections.is_empty(),
            "Create a section before setting section {}",
            slot.label().to_lowercase()
        );
        if sections.len() == 1 {
            return Ok(SectionConductorStart::OpenParameter(ParamRef::Section {
                section: sections[0].id,
                slot,
            }));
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
        Ok(SectionConductorStart::Picker(self.open_picker(
            Picker::choices(
                format!("SET SECTION {}", slot.label().to_ascii_uppercase()),
                "Section conductor unchanged",
                items,
                None,
                |section| Pick::Parameter(ParamRef::Section { section, slot }),
            ),
        )))
    }

    pub(in crate::controller) fn open_bank_add_launchable_picker(
        &mut self,
        doc: &Document,
        lane: Id,
    ) -> Result<String> {
        let project = doc.project();
        let lane_obj = project.lane(lane).context("Lane missing")?;
        ensure!(
            lane_obj.launch.len() < cadence_core::material::MAX_LANE_LAUNCHABLES,
            "Lane '{}' already has {} launchable slots",
            lane_obj.name,
            cadence_core::material::MAX_LANE_LAUNCHABLES
        );
        let lane_name = lane_obj.name.clone();
        let existing: HashSet<Id> = lane_obj.launch.iter().map(|e| e.node).collect();
        let mut candidates = self
            .visible_nodes(project)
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
                (
                    in_use,
                    (Pick::Launch(lane, Some(n.id)), n.display_name(), detail),
                )
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|(in_use, _)| *in_use);
        let mut items: Vec<_> = candidates.into_iter().map(|(_, item)| item).collect();
        items.push((
            Pick::Launch(lane, None),
            "[+] New Notes Pattern".into(),
            format!("Create a fresh 1-bar Notes pattern and add it to {lane_name}"),
        ));
        Ok(self.open_picker(Picker::actions(
            format!("ADD LAUNCH SLOT · {lane_name}"),
            "No launchable added to lane",
            items,
        )))
    }

    pub(in crate::controller) fn open_move_effect_rack_picker(
        &mut self,
        document: &Document,
        device: Id,
    ) -> Result<String> {
        let project = document.project();
        let (owner, effect) = project.device(device).context("Effect missing")?;
        let choices = crate::workspace::mixer::strips(project)
            .filter(|r| {
                r.rack_ref() == owner || r.chain.len() < cadence_core::mixer::MAX_CHAIN_EFFECTS
            })
            .map(|r| {
                let current = if owner == r.rack_ref() {
                    "current · "
                } else {
                    ""
                };
                (
                    r.rack_ref(),
                    r.name.clone(),
                    format!("{} · {current}{} FX", r.role().label(), r.chain.len()),
                )
            });
        Ok(self.open_picker(Picker::choices(
            format!("MOVE EFFECT TO RACK · {}", effect.name),
            "Effect rack unchanged",
            choices,
            Some(&owner),
            |rack| Pick::MoveEffect(device, rack),
        )))
    }

    pub(in crate::controller) fn open_place_existing_on_lane_picker(
        &mut self,
        document: &Document,
        lane: Id,
        start_step: u32,
    ) -> Result<String> {
        let lane_name = document
            .project()
            .lane(lane)
            .context("Lane missing")?
            .name
            .clone();
        let project = document.project();
        let mut items: Vec<Row<Pick>> = self
            .visible_nodes(project)
            .filter(|n| project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes))
            .map(|n| {
                (
                    Pick::Place(lane, start_step, Some(n.id)),
                    n.display_name(),
                    n.body.summary(),
                )
            })
            .collect();
        items.insert(
            0,
            (
                Pick::Place(lane, start_step, None),
                "[+] New Notes Pattern".into(),
                format!("Create a fresh Notes pattern and place on {lane_name}"),
            ),
        );
        Ok(self.open_picker(Picker::actions(
            format!("PLACE MATERIAL ON {lane_name}"),
            "Nothing placed",
            items,
        )))
    }

    pub(in crate::controller) fn open_cycle_boundary_picker(
        &mut self,
        document: &Document,
    ) -> Result<String> {
        let project = document.project();
        let items: Vec<Row<Id>> = self
            .visible_nodes(project)
            .map(|n| {
                (
                    n.id,
                    n.display_name(),
                    format!(
                        "{} · {} steps",
                        n.body.summary(),
                        project.editor_period(n.id).unwrap_or(1)
                    ),
                )
            })
            .collect();
        ensure!(
            !items.is_empty(),
            "Create a node before selecting a Cycle launch boundary"
        );
        let current = match project.timing.launch {
            cadence_core::material::Boundary::Cycle { node } => Some(node),
            _ => None,
        };
        Ok(self.open_picker(Picker::choices(
            "LAUNCH QUANTIZE · CYCLE NODE",
            "Launch quantize unchanged",
            items,
            current.as_ref(),
            Pick::Cycle,
        )))
    }

    pub(in crate::controller) fn open_filter_env_source_picker(
        &mut self,
        document: &Document,
        device: Id,
    ) -> Result<String> {
        let (_, dev) = document
            .project()
            .device(device)
            .context("Effect missing")?;
        let current_node = match dev.kind {
            cadence_core::mixer::EffectKind::Filter(fp) => fp.env_node_id,
            _ => bail!("Only Filter effects support a rhythmic envelope source"),
        };
        let dev_name = dev.name.clone();
        let bank_count = document.filter_grooves_bank().len();
        let bank_desc = if bank_count == 0 {
            "Built-in bank (empty · neutral pulse)".into()
        } else {
            format!(
                "Built-in bank ({bank_count} groove{})",
                if bank_count == 1 { "" } else { "s" }
            )
        };
        let mut items = vec![(None, "Groove Bank".into(), bank_desc)];
        for nid in document.filter_env_node_candidates() {
            if let Some(node) = document.project().node(nid) {
                let period = document.project().editor_period(nid)?;
                let detail = if period > 64 {
                    format!("{} · {period} steps (64-step window)", node.body.summary())
                } else {
                    format!("{} · {period} steps", node.body.summary())
                };
                items.push((Some(nid), node.display_name(), detail));
            }
        }
        Ok(self.open_picker(Picker::choices(
            format!("FILTER ENV SOURCE · {dev_name}"),
            "Env source unchanged",
            items,
            Some(&current_node),
            |node| Pick::FilterSource(device, node),
        )))
    }

    pub(in crate::controller) fn open_graph_route_rack_picker(
        &mut self,
        document: &Document,
        rack: Id,
    ) -> Result<String> {
        let r = document.project().rack(rack).context("Rack missing")?;
        ensure!(
            r.role() != RackRole::Return,
            "Return racks always route directly to Master"
        );
        let rack_name = r.name.clone();
        let current_out = r.out.output;
        let targets = cadence_core::mixer::valid_output_targets(&document.project().racks, rack);
        let items: Vec<Row<RackRef>> = targets
            .into_iter()
            .map(|dest| match dest {
                RackRef::Master => (
                    RackRef::Master,
                    "Master".into(),
                    "Master output rack".into(),
                ),
                RackRef::Rack(gid) => {
                    let gname =
                        workspace::mixer::label(document.project(), RackRef::Rack(gid)).to_string();
                    let next = document.project().rack(gid).map_or("Master".into(), |g| {
                        workspace::mixer::label(document.project(), g.out.output).to_string()
                    });
                    (dest, gname, format!("Bus rack → {next}"))
                }
            })
            .collect();
        Ok(self.open_picker(Picker::choices(
            format!("ROUTE OUTPUT · {rack_name}"),
            "Routing unchanged",
            items,
            Some(&current_out),
            |output| Pick::action(RackOp::SetRackOutput { rack, output }),
        )))
    }

    pub(in crate::controller) fn open_graph_cable_picker(
        &mut self,
        title: String,
        entries: Vec<Row<GraphCable>>,
        delete: bool,
    ) -> Result<String> {
        ensure!(!entries.is_empty(), "No cables available");
        Ok(self.open_picker(Picker::choices(
            title,
            "Cables unchanged",
            entries,
            None,
            |cable| Pick::GraphCable { cable, delete },
        )))
    }

    pub(in crate::controller) fn open_rack_add_module_picker(
        &mut self,
        project: &Project,
        rack: Id,
    ) -> Result<String> {
        let voice = project.voice_patch(rack).context("Voice Rack missing")?;
        let z_idx = voice.clamp_zone_index(self.workspace().rack_ui_for_rack(rack).zone_cursor);
        let zone = voice.zones.get(z_idx).context("Rack zone missing")?;
        ensure!(
            zone.modules.len() < cadence_core::rack::MAX_MODULES_PER_ZONE,
            "Zone '{}' already has the maximum {} modules",
            zone.name,
            cadence_core::rack::MAX_MODULES_PER_ZONE
        );
        let zone_id = zone.id;
        let zone_name = zone.name.clone();
        let items = ModuleKindTag::ADDABLE.iter().copied().map(|tag| {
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
                ModuleKindTag::Resonator => "Modal physical resonator · String/Bar/Membrane/Plate",
                ModuleKindTag::Out => "Voice output stage",
            };
            (tag, tag.label().into(), desc.into())
        });
        Ok(self.open_picker(Picker::choices(
            format!("ADD MODULE · {zone_name}"),
            "No module added",
            items,
            None,
            |kind| {
                Pick::action(RackOp::AddModule {
                    rack,
                    zone: zone_id,
                    kind,
                    name: None,
                })
            },
        )))
    }

    pub(in crate::controller) fn open_rack_add_zone_picker(
        &mut self,
        project: &Project,
        rack: Id,
    ) -> Result<String> {
        let r = project.rack(rack).context("Rack missing")?;
        let voice = r.voice_patch().context("Rack has no voice stage")?;
        let rack_name = r.name.clone();
        let zone = voice
            .zones
            .get(self.workspace().active_zone_index(rack, voice))
            .context("Zone missing")?;
        let active_zone = &zone.name;
        let items = vec![
            (
                Pick::ZoneTemplate(rack, AddZoneTemplate::BlankSampler),
                "Blank Sampler".into(),
                "New [Sampler → Out] zone ready for sample load".into(),
            ),
            (
                Pick::ZoneTemplate(rack, AddZoneTemplate::SynthPad),
                "Synth Pad".into(),
                "New fixed-pitch Synth drum/percussion voice on next free key".into(),
            ),
            (
                Pick::ZoneTemplate(rack, AddZoneTemplate::BlankModular),
                "Blank Modular".into(),
                "Clean Eurorack canvas (Out module ready to patch)".into(),
            ),
            (
                Pick::ZoneSample(rack),
                "Sample Browser…".into(),
                "Browse audio files and add a new sample-loaded zone".into(),
            ),
            (
                Pick::PresetBrowser { rack, zone: None },
                "From Preset (New Zone)…".into(),
                "Append any single-zone Rack preset as a new zone".into(),
            ),
            (
                Pick::PresetBrowser {
                    rack,
                    zone: Some(zone.id),
                },
                format!("Load Preset into '{active_zone}'…"),
                "Replace the active zone's voice from a single-zone preset".into(),
            ),
            (
                Pick::WorkflowKind(WorkflowKind::ZoneImportFolder(rack)),
                "Import Sample Folder…".into(),
                "Scan a folder of audio files into key-mapped kit zones".into(),
            ),
            (
                Pick::ZoneTemplate(rack, AddZoneTemplate::BlankSynthKit),
                "Blank Synth Kit".into(),
                "Seed pure-synthesis starter drum pads (BD, SD, CH, OH with hat choke group)"
                    .into(),
            ),
        ];
        Ok(self.open_picker(Picker::actions(
            format!("ADD ZONE · {rack_name}"),
            "Zones unchanged",
            items,
        )))
    }

    pub(in crate::controller) fn open_rack_zone_preset_picker(
        &mut self,
        project: &Project,
        assets: &AssetCatalogs,
        rack: Id,
        zone: Option<u16>,
    ) -> Result<String> {
        let owner = project.voice_rack(rack).context("Rack missing")?;
        let title = if let Some(id) = zone {
            let name = &project
                .voice_patch(rack)
                .and_then(|patch| patch.zone(id))
                .context("Zone missing")?
                .name;
            format!("LOAD PRESET INTO ZONE · {name}")
        } else {
            format!("ADD ZONE FROM PRESET · {}", owner.name)
        };
        let mut entries: Vec<Row<String>> = assets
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
        Ok(self.open_picker(Picker::choices(
            title,
            "Zones unchanged",
            entries,
            None,
            |id| Pick::ZonePreset { rack, zone, id },
        )))
    }

    fn rack_cable_target_candidates(
        zone: &cadence_core::rack::RackZone,
        from_module: u16,
        src_tag: ModuleKindTag,
        existing_cable: Option<PatchCable>,
    ) -> Vec<Row<(u16, InPort)>> {
        let mut candidates: Vec<(u8, Row<(u16, InPort)>)> = Vec::new();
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
                    (
                        (dst.id, port),
                        format!("{}.{}", dst.name, port.short_label()),
                        detail,
                    ),
                ));
            }
        }
        candidates.sort_by_key(|(rank, _)| *rank);
        candidates.into_iter().map(|(_, item)| item).collect()
    }

    pub(in crate::controller) fn open_rack_repatch_cable_picker(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        cable_id: u16,
    ) -> Result<String> {
        let voice = project.voice_patch(rack).context("Voice Rack missing")?;
        let zone = voice.zone(zone_id).context("Rack zone missing")?;
        let cable = *zone.cable(cable_id).context("Patchbay cable missing")?;
        let src = zone
            .module(cable.from_module)
            .context("Source module missing")?;
        let src_name = src.name.clone();
        let items = Self::rack_cable_target_candidates(
            zone,
            cable.from_module,
            src.kind.tag(),
            Some(cable),
        );
        ensure!(
            !items.is_empty(),
            "No valid destination ports available to re-patch c{cable_id}"
        );
        Ok(self.open_picker(Picker::choices(
            format!("RE-PATCH c{cable_id} FROM {src_name} → TARGET.PORT"),
            "Cables unchanged",
            items,
            Some(&(cable.to_module, cable.to_port)),
            |(to, port)| Pick::Repatch {
                rack,
                zone: zone_id,
                cable: cable_id,
                to,
                port,
            },
        )))
    }

    pub(in crate::controller) fn open_rack_connect_cable_picker(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        from_module: u16,
    ) -> Result<String> {
        let voice = project.voice_patch(rack).context("Voice Rack missing")?;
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
        let items = Self::rack_cable_target_candidates(zone, from_module, src.kind.tag(), None);
        ensure!(
            !items.is_empty(),
            "No valid input ports available in zone '{zone_name}'"
        );
        Ok(self.open_picker(Picker::choices(
            format!("PATCH FROM {src_name} → TARGET.PORT"),
            "Cables unchanged",
            items,
            None,
            |(to, port)| Pick::Patch {
                rack,
                zone: zone_id,
                from: from_module,
                to,
                port,
            },
        )))
    }

    pub(in crate::controller) fn open_rack_select_cable_picker(
        &mut self,
        project: &Project,
        rack: Id,
        zone_id: u16,
        attached: &[u16],
    ) -> Result<String> {
        let voice = project.voice_patch(rack).context("Voice Rack missing")?;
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
                cid,
                format!(
                    "#{cid} {src_name} → {dst_name}.{}",
                    cable.to_port.short_label()
                ),
                detail,
            ));
        }
        ensure!(!items.is_empty(), "No attached cables found");
        Ok(self.open_picker(Picker::choices(
            "EDIT PATCH CABLE AMOUNT",
            "Cables unchanged",
            items,
            None,
            |cable| Pick::Cable {
                rack,
                zone: zone_id,
                cable,
            },
        )))
    }

    pub(in crate::controller) fn open_macro_bind_picker(
        &mut self,
        params: Parameters<'_>,
        slot: u8,
    ) -> Result<String> {
        let project = params.project();
        let existing_bindings: Vec<ParamRef> = project
            .macro_control(slot)
            .map(|m| m.bindings.iter().map(|b| b.target).collect())
            .unwrap_or_default();
        ensure!(
            existing_bindings.len() < MAX_MACRO_BINDINGS,
            "Macro M{} already has the maximum {MAX_MACRO_BINDINGS} bindings",
            usize::from(slot) + 1
        );
        let all = params.all_bindable_macro_targets();
        ensure!(
            !all.is_empty(),
            "No bindable parameters exist in this project yet"
        );
        let mname = project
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
        Ok(self.open_picker(Picker::choices(
            format!("BIND TARGET → M{} {mname}", usize::from(slot) + 1),
            "No binding added",
            rows,
            None,
            |target| {
                Pick::action(ParamOp::BindMacro {
                    index: slot,
                    target,
                    min: 0.0,
                    max: 1.0,
                })
            },
        )))
    }

    pub(in crate::controller) fn open_graph_add_picker(&mut self) -> Result<String> {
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
        Ok(self.open_picker(Picker::choices(
            "ADD GRAPH CONNECTION",
            "Nothing added",
            rows,
            None,
            Pick::WorkflowKind,
        )))
    }

    pub(in crate::controller) fn open_mixer_add_picker(
        &mut self,
        project: &Project,
        rack: RackRef,
    ) -> Result<String> {
        let name = workspace::mixer::label(project, rack);
        let mut rows = vec![(
            WorkflowKind::Effect,
            "Add Chain Effect…".into(),
            format!("Add EQ, Filter, Comp, Drive, Delay, Chorus, Reverb, or Limiter on {name}"),
        )];
        if project.rack_ref(rack).is_some_and(|r| r.role().can_send()) {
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
        Ok(self.open_picker(Picker::choices(
            format!("ADD TO MIXER · {name}"),
            "Nothing added",
            rows,
            None,
            |kind| Pick::Workflow(rack, kind),
        )))
    }

    pub(in crate::controller) fn open_midi_port_picker(
        &mut self,
        hardware: &Hardware,
        is_input: bool,
    ) -> Result<String> {
        let midi = hardware.capture().midi();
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
        Ok(self.open_picker(Picker::choices(
            title,
            "MIDI settings unchanged",
            rows,
            Some(&connected.map(str::to_owned)),
            |port| {
                Pick::Device(if is_input {
                    DeviceChoice::MidiIn(port)
                } else {
                    DeviceChoice::MidiOut(port)
                })
            },
        )))
    }

    pub(in crate::controller) fn open_midi_profile_picker(
        &mut self,
        hardware: &Hardware,
    ) -> Result<String> {
        use cadence_core::midi_map::MidiProfile;
        let current = hardware
            .capture()
            .midi()
            .custom_profile()
            .is_none()
            .then(|| {
                MidiProfile::BUILTIN_IDS
                    .iter()
                    .copied()
                    .find(|&id| id == hardware.config().midi_profile)
            })
            .flatten();
        let rows = MidiProfile::BUILTIN_IDS.iter().map(|&id| {
            let profile = MidiProfile::by_id(id);
            (
                id,
                profile.name,
                format!(
                    "{} bindings · feedback {}",
                    profile.mappings.len(),
                    profile.feedback.label()
                ),
            )
        });
        let mut picker = Picker::choices(
            "MIDI CONTROLLER PROFILE",
            "MIDI settings unchanged",
            rows,
            current.as_ref(),
            |id| Pick::Device(DeviceChoice::Profile(id.to_owned())),
        );
        for (target, name, detail) in [
            (
                FileHubTarget::LoadMidiProfile,
                "Load Custom Profile (.midi.json)…",
                "Browse or import a custom controller profile JSON via File Hub",
            ),
            (
                FileHubTarget::SaveMidiProfile,
                "Save Active Profile (.midi.json)…",
                "Export active profile and user MIDI Learn mappings via File Hub",
            ),
        ] {
            picker.list.entries.push(Item {
                choice: Pick::FileHub(target),
                name: name.into(),
                detail: detail.into(),
                current: false,
            });
        }
        Ok(self.open_picker(picker))
    }

    pub(in crate::controller) fn open_slice_to_kit_picker(
        &mut self,
        document: &Document,
        assets: &AssetCatalogs,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Result<String> {
        let key = cadence_core::rack::module_sample_key(rack, zone, module);
        let smp = crate::param_ops::sampler_module(document.project(), key)
            .context("Sampler module missing")?;
        let sample = assets
            .resolved()
            .sample(key)
            .context("Load a sample before slicing to a Rack kit")?;
        let pad_count = smp.kit_markers(sample.frames)?.count();
        let items = vec![
            (
                Pick::action(SampleSongOp::SliceToRackKit{rack,zone,module,replace_existing:false,create_node:true,choke_group:Some(1),kit_name:None}),
                format!("New Rack Kit + Slice Notes Node ({pad_count} pads)"),
                "Creates a new chromatic Voice Rack Kit (C2+), sequential Notes node & Arrange Placement".into(),
            ),
            (
                Pick::action(SampleSongOp::SliceToRackKit{rack,zone,module,replace_existing:false,create_node:false,choke_group:Some(1),kit_name:None}),
                format!("New Rack Kit Only ({pad_count} pads)"),
                "Creates a new chromatic Voice Rack Kit (C2+) with choke group 1".into(),
            ),
            (
                Pick::action(SampleSongOp::SliceToRackKit{rack,zone,module,replace_existing:true,create_node:false,choke_group:Some(1),kit_name:None}),
                format!("Replace Current Rack with Sliced Kit ({pad_count} pads)"),
                "Replaces this Rack's voice zones with the sliced kit (single undoable step)".into(),
            ),
        ];
        Ok(self.open_picker(Picker::actions(
            format!("SLICE TO RACK KIT · {} ({pad_count} pads)", sample.name),
            "Slice to Rack Kit cancelled",
            items,
        )))
    }

    pub(in crate::controller) fn open_midi_pad_mode_picker(
        &mut self,
        hardware: &Hardware,
    ) -> Result<String> {
        let rows = MidiPadMode::ALL.iter().copied().map(|mode| {
            let desc = match mode {
                MidiPadMode::Notes => "Play Rack kits & instruments directly with pad velocity",
                MidiPadMode::Sections => "Pads 1–8 jump directly to Song Sections 1–8",
                MidiPadMode::Mutes => "Pads 1–8 toggle Lane Mutes 1–8",
            };
            (mode, mode.label().into(), desc.into())
        });
        Ok(self.open_picker(Picker::choices(
            "PERFORMANCE PAD MODE",
            "MIDI settings unchanged",
            rows,
            Some(&hardware.config().midi_pad_mode),
            |mode| Pick::Device(DeviceChoice::PadMode(mode)),
        )))
    }

    pub(in crate::controller) fn open_midi_add_mapping_picker(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
    ) -> Result<String> {
        use cadence_core::midi_map::MidiTransportAction;
        let project = playback.document().project();
        let params = Parameters::for_edit(playback, assets, self.workspace().arrange().step);
        let mut items = Vec::new();
        let mut push_target = |target: MidiTarget, name: String, detail: String| {
            items.push((
                Pick::Device(DeviceChoice::Learn(target, name.clone())),
                name,
                detail,
            ));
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
            let mname = project.macro_control(slot as u8).map_or_else(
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
        let sec_count = project.sections.len().max(8);
        for index in 0..sec_count {
            let label = project.sections.get(index).map_or_else(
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
        let lane_count = project.lanes.len().max(4);
        for lane_index in 0..lane_count {
            let lane_name = project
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
            if let Some(lane) = project.lanes.get(lane_index) {
                for (slot_index, launch) in lane.launch.iter().enumerate() {
                    let nname = playback.lane_launch_label(lane.id, launch.node);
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
        for (address, label, current) in params.all_bindable_macro_targets() {
            if address == master_gain {
                continue;
            }
            push_target(
                MidiTarget::Param { address },
                label,
                format!("Direct parameter · {current}"),
            );
        }

        Ok(self.open_picker(Picker::actions(
            "ADD MIDI MAPPING",
            "No MIDI mapping added",
            items,
        )))
    }

    pub(in crate::controller) fn open_audio_output_picker(
        &mut self,
        hardware: &Hardware,
    ) -> Result<String> {
        let inventory = &hardware.capture().devices().inventory;
        let detail = match &inventory.active_output {
            Some(active) => format!("Follow OS default output (active: {active})"),
            None => "Follow OS default audio output device".into(),
        };
        let rows = std::iter::once((None, "System Default".into(), detail)).chain(
            audio_device_rows(&inventory.outputs, inventory.active_output.as_deref()),
        );
        Ok(self.open_picker(Picker::choices(
            "AUDIO OUTPUT DEVICE",
            "Audio device settings unchanged",
            rows,
            Some(&hardware.config().audio_output_device),
            |value| Pick::Device(DeviceChoice::Output(OutputEdit::Device(value))),
        )))
    }

    pub(in crate::controller) fn open_audio_input_picker(
        &mut self,
        hardware: &Hardware,
    ) -> Result<String> {
        let rows = std::iter::once((
            None,
            "None".into(),
            "Disable audio input (no OS microphone stream opened)".into(),
        ))
        .chain(audio_device_rows(
            &hardware.capture().devices().inventory.inputs,
            None,
        ));
        Ok(self.open_picker(Picker::choices(
            "AUDIO INPUT DEVICE",
            "Audio device settings unchanged",
            rows,
            Some(&hardware.config().audio_input_device),
            |value| Pick::Device(DeviceChoice::from(InputEdit::Device(value))),
        )))
    }

    pub(in crate::controller) fn open_audio_sample_rate_picker(
        &mut self,
        hardware: &Hardware,
    ) -> Result<String> {
        let active = hardware.capture().devices().inventory.active_sample_rate;
        let detail = if active > 0 {
            format!(
                "Use hardware device default (active: {})",
                crate::devices::format_sample_rate(active)
            )
        } else {
            "Use hardware device default sample rate".into()
        };
        let rows = std::iter::once((None, "Auto (Device)".into(), detail)).chain(
            hardware.available_sample_rates().into_iter().map(|rate| {
                let suffix = if active == rate { " · Active" } else { "" };
                (
                    Some(rate),
                    crate::devices::format_sample_rate(rate),
                    format!("{rate} Hz{suffix}"),
                )
            }),
        );
        Ok(self.open_picker(Picker::choices(
            "AUDIO SAMPLE RATE",
            "Audio device settings unchanged",
            rows,
            Some(&hardware.config().audio_sample_rate),
            |value| Pick::Device(DeviceChoice::Output(OutputEdit::SampleRate(value))),
        )))
    }

    pub(in crate::controller) fn open_audio_buffer_size_picker(
        &mut self,
        hardware: &Hardware,
    ) -> Result<String> {
        let sr = hardware.effective_audio_sample_rate(0);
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
        .chain(hardware.available_buffer_sizes().into_iter().map(|frames| {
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
        Ok(self.open_picker(Picker::choices(
            "AUDIO BUFFER SIZE",
            "Audio device settings unchanged",
            rows,
            Some(&hardware.config().audio_buffer_size),
            |value| Pick::Device(DeviceChoice::Output(OutputEdit::BufferSize(value))),
        )))
    }

    pub(in crate::controller) fn activate_pick(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        pick: Pick,
    ) -> Result<PickOutcome> {
        let doc = playback.document();
        let project = doc.project();
        let fields = value_editor::Fields::new(playback, self.workspace(), assets);
        let outcome = match pick {
            Pick::Author(action) => PickOutcome::Author(*action),
            Pick::WorkflowKind(kind) => PickOutcome::Workflow(kind),
            Pick::FileHub(target) => PickOutcome::FileHub(target),
            Pick::Device(choice) => PickOutcome::Device(choice),
            Pick::Pin(pin) => PickOutcome::Prompt(fields.begin_pin_value_input(pin)?),
            Pick::Parameter(address) => PickOutcome::OpenParameter(address),
            Pick::Workflow(rack, kind) => {
                let mut context = self.workflow_context(playback, assets);
                context.rack = Some(rack);
                PickOutcome::PresentSheet(
                    self.begin_workflow_with_context(playback, assets, kind, context)?,
                )
            }
            Pick::Launch(lane, node) => PickOutcome::Select(SelectionEdit::Launch { lane, node }),
            Pick::Place(lane, step, node) => PickOutcome::Select(match node {
                Some(node) => SelectionEdit::PlaceNode { lane, node, step },
                None => SelectionEdit::CreatePlacement { lane, step },
            }),
            Pick::ReplaceNode(placement, node) => {
                PickOutcome::Select(SelectionEdit::ReplacePlacement { placement, node })
            }
            Pick::ReplaceRack { lane, rack, .. } => PickOutcome::Author(
                ScoreEdit::UpdateLane {
                    lane,
                    rack: Some(rack),
                    voice: None,
                }
                .into(),
            ),
            Pick::MoveEffect(device, rack) => {
                let (owner, _) = project.device(device).context("Effect device missing")?;
                if owner == rack {
                    PickOutcome::Message("Effect already on that rack".into())
                } else {
                    let position = project
                        .rack_chain(rack)
                        .context("Destination missing")?
                        .len();
                    PickOutcome::Author(
                        RackOp::MoveEffect {
                            device,
                            rack,
                            position,
                        }
                        .into(),
                    )
                }
            }
            Pick::FilterSource(device, node) => {
                PickOutcome::Author(RackOp::SetFilterEnvSource { device, node }.into())
            }
            Pick::Cycle(node) => PickOutcome::Author(
                ScoreEdit::SetTiming {
                    launch: Some(cadence_core::material::Boundary::Cycle { node }),
                    edits: None,
                    late_tolerance_steps: None,
                }
                .into(),
            ),
            Pick::Link(action) => {
                PickOutcome::Link(self.execute_link_menu_action(playback, assets, action)?)
            }
            Pick::GraphCable {
                cable,
                delete: true,
            } => PickOutcome::Author(cable.unlink()),
            Pick::GraphCable {
                cable,
                delete: false,
            } => PickOutcome::GraphCable(self.edit_graph_cable(playback, assets, cable)?),
            Pick::ZoneTemplate(rack, template) => {
                PickOutcome::ZoneAddition(rack, crate::zones::ZoneAddition::Template(template))
            }
            Pick::ZoneSample(rack) => PickOutcome::Browse(browser::BrowserTarget::AddZone { rack }),
            Pick::PresetBrowser { rack, zone } => PickOutcome::Message(
                self.open_rack_zone_preset_picker(project, assets, rack, zone)?,
            ),
            Pick::ZonePreset { rack, zone, id } => match zone {
                Some(zone) => PickOutcome::ZoneEdit(rack, zone, crate::zones::ZoneEdit::Preset(id)),
                None => PickOutcome::ZoneAddition(rack, crate::zones::ZoneAddition::Preset(id)),
            },
            Pick::Patch {
                rack,
                zone,
                from,
                to,
                port,
            } => PickOutcome::Prompt(
                fields.begin_rack_cable_amount_input(rack, zone, from, to, port)?,
            ),
            Pick::Repatch {
                rack,
                zone,
                cable,
                to,
                port,
            } => PickOutcome::Select(SelectionEdit::Repatch {
                rack,
                zone,
                cable,
                to,
                port,
            }),
            Pick::Cable { rack, zone, cable } => {
                PickOutcome::OpenParameter(self.edit_patch_cable(project, rack, zone, cable)?)
            }
            Pick::Stage { tile, name, body } => {
                PickOutcome::Select(SelectionEdit::Stage(editing::StageEdit::Insert {
                    tile,
                    name,
                    body: *body,
                }))
            }
            Pick::Side {
                tile,
                node,
                slot,
                expected,
                with,
            } => PickOutcome::Select(SelectionEdit::Stage(editing::StageEdit::Side {
                tile,
                node,
                slot,
                expected,
                with,
            })),
            Pick::Use {
                lane,
                placement,
                step,
            } => PickOutcome::Visit(workspace::Visit::ScoreBlock {
                lane,
                placement,
                step,
            }),
        };
        Ok(outcome)
    }

    pub(in crate::controller) fn edit_graph_cable(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        cable: GraphCable,
    ) -> Result<GraphCableOutcome> {
        match cable {
            GraphCable::Send { source, target, .. } => {
                let mut context = self.workflow_context(playback, assets);
                context.rack = Some(RackRef::Rack(source));
                context.send_target = Some(target);
                self.begin_workflow_with_context(playback, assets, WorkflowKind::Send, context)
                    .map(GraphCableOutcome::PresentSheet)
            }
            GraphCable::Modulation(id) => self
                .begin_workflow(playback, assets, WorkflowKind::EditModulation(id))
                .map(GraphCableOutcome::PresentSheet),
            GraphCable::MacroBinding { index, binding } => {
                Ok(GraphCableOutcome::OpenMacro { index, binding })
            }
            GraphCable::Duck(id) => self
                .begin_workflow(playback, assets, WorkflowKind::EditDuck(id))
                .map(GraphCableOutcome::PresentSheet),
            GraphCable::BusRoute { rack, .. } => self
                .open_graph_route_rack_picker(playback.document(), rack)
                .map(GraphCableOutcome::Message),
            GraphCable::FilterEnv { device, .. } => Ok(GraphCableOutcome::Visit(
                workspace::Visit::FilterSource(device),
            )),
        }
    }
}

/// Narrow outcome of opening a section conductor slot picker (or jumping straight to the single section).
pub(in crate::controller) enum SectionConductorStart {
    Picker(String),
    OpenParameter(ParamRef),
}

/// Narrow outcome of editing a graph cable.
pub(in crate::controller) enum GraphCableOutcome {
    PresentSheet(Box<PropertySheet>),
    OpenMacro { index: u8, binding: usize },
    Message(String),
    Visit(workspace::Visit),
}

/// Narrow outcome of activating a picked item.
pub(in crate::controller) enum PickOutcome {
    Message(String),
    Author(SongOp),
    Workflow(WorkflowKind),
    FileHub(FileHubTarget),
    Device(DeviceChoice),
    Prompt(value_editor::ValuePrompt),
    OpenParameter(ParamRef),
    PresentSheet(Box<PropertySheet>),
    Select(SelectionEdit),
    Link(links::LinkChooseOutcome),
    GraphCable(GraphCableOutcome),
    ZoneAddition(Id, crate::zones::ZoneAddition),
    ZoneEdit(Id, u16, crate::zones::ZoneEdit),
    Browse(browser::BrowserTarget),
    Visit(workspace::Visit),
}

/// Narrow outcome of committing a picker row selection.
pub(in crate::controller) enum ChooseOutcome {
    Message(String),
    Picked(Box<Pick>),
}

/// Narrow outcome of a keystroke in an open picker overlay.
pub(in crate::controller) enum PickerKeyOutcome {
    Done,
    Message(String),
    Cancelled(&'static str),
    Picked(Box<Pick>),
    PlayOrStopPreview,
    Audition(AuditionRequest),
}

impl GraphCable {
    pub(crate) fn unlink(self) -> SongOp {
        match self {
            Self::Send { source, target, .. } => RackOp::SetRackSend {
                rack: source,
                target,
                amount: None,
            }
            .into(),
            Self::Modulation(modulation) => ParamOp::DeleteModulation { modulation }.into(),
            Self::Duck(duck) => RackOp::DeleteDuck { duck }.into(),
            Self::FilterEnv { device, .. } => {
                RackOp::SetFilterEnvSource { device, node: None }.into()
            }
            Self::BusRoute { rack, .. } => RackOp::SetRackOutput {
                rack,
                output: RackRef::Master,
            }
            .into(),
            Self::MacroBinding { index, binding } => ParamOp::UnbindMacro {
                index,
                binding: Some(binding),
            }
            .into(),
        }
    }
}

impl OverlayStack {
    pub(in crate::controller::editor) fn choose_picked(
        &mut self,
        row: Option<usize>,
    ) -> Result<ChooseOutcome> {
        let picker = self.picker().context("Picker closed")?;
        let index = row.unwrap_or(picker.list.cursor);
        let Some(selected) = picker
            .list
            .visible_indices(Picker::matches)
            .get(index)
            .copied()
        else {
            let count = picker.list.visible_count(Picker::matches);
            return Ok(ChooseOutcome::Message(if count == 0 {
                "No matching choices · try a different filter".into()
            } else {
                format!("Choice {} out of range (1..={count})", index + 1)
            }));
        };
        let picker = self.take_picker().context("Picker closed")?;
        let choice = picker
            .list
            .entries
            .into_iter()
            .nth(selected)
            .context("The selected choice changed")?
            .choice;
        Ok(ChooseOutcome::Picked(Box::new(choice)))
    }

    pub(in crate::controller::editor) fn handle_picker(
        &mut self,
        project: &Project,
        workspace: &workspace::Workspace,
        key: KeyEvent,
    ) -> Result<PickerKeyOutcome> {
        let picker = self.picker_mut().context("Picker closed")?;
        if key.kind == KeyEventKind::Press
            && !picker.searching()
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            if let KeyCode::Char(c @ '0'..='9') = key.code {
                let index = if c == '0' {
                    9
                } else {
                    c as usize - '1' as usize
                };
                return Ok(match self.choose_picked(Some(index))? {
                    ChooseOutcome::Message(msg) => PickerKeyOutcome::Message(msg),
                    ChooseOutcome::Picked(pick) => PickerKeyOutcome::Picked(pick),
                });
            }
        }
        let searching = picker.searching();
        let outcome = picker.list.handle_key(key, Picker::matches);
        Ok(match outcome {
            FilterListKeyOutcome::CancelBrowser => {
                let label = picker.cancel;
                self.take_picker();
                PickerKeyOutcome::Cancelled(label)
            }
            FilterListKeyOutcome::CommitBrowser => match self.choose_picked(None)? {
                ChooseOutcome::Message(msg) => PickerKeyOutcome::Message(msg),
                ChooseOutcome::Picked(pick) => PickerKeyOutcome::Picked(pick),
            },
            FilterListKeyOutcome::ToggleTransport => PickerKeyOutcome::PlayOrStopPreview,
            FilterListKeyOutcome::Unhandled
                if commands::browser::PickerVerb::resolve(key)
                    == Some(commands::browser::PickerVerb::Audition) =>
            {
                picker
                    .audition(project, workspace)
                    .map_or(PickerKeyOutcome::Done, PickerKeyOutcome::Audition)
            }
            _ if searching != picker.searching()
                || outcome == FilterListKeyOutcome::PreviewChanged =>
            {
                PickerKeyOutcome::Message(picker.choice_status())
            }
            _ => PickerKeyOutcome::Done,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_picker_only_offers_audition_for_playable_material() {
        let mut app = App::new_in_memory(Project::demo(), "placements.json".into()).unwrap();
        let lane = app.document().project().lanes[0].id;
        app.studio(crate::StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.view(Cursor::Score(Some(lane), 0)).unwrap();
        app.open_menu(
            RadialTarget::ArrangeLane { lane_id: lane },
            RadialOrigin::Keyboard,
        )
        .unwrap();
        let ring = app
            .editor()
            .overlays()
            .radial()
            .unwrap()
            .active_ring()
            .unwrap();
        let index = ring
            .petals
            .iter()
            .position(|item| {
                matches!(
                    item.kind,
                    RadialPetalKind::Action {
                        command: RadialCommand::PlaceExistingOnLane { .. },
                        ..
                    }
                )
            })
            .unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(pointer::SheetOp::Ring(pointer::RingOp::Activate { index })),
        )
        .unwrap();
        assert!(
            !app.projection(&Default::default())
                .picker()
                .unwrap()
                .audition
        );
        app.press_key("A").unwrap();
        assert!(!app.playback().is_any_auditioning());
        app.press_key("Down").unwrap();
        assert!(
            app.projection(&Default::default())
                .picker()
                .unwrap()
                .audition
        );
        app.press_key("A").unwrap();
        assert!(app.playback().is_any_auditioning());
        app.press_key("Esc").unwrap();
        assert!(!app.playback().is_any_auditioning());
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
