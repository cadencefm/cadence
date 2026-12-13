//! Pickers: a list over the working deck that filters as you type after `/`,
//! chooses with a digit or Enter, and auditions with `A`.
use super::links::LinkMenuAction;
use super::*;
use crate::layout::TileId;
use crate::preview_browser::{FilterListKeyOutcome, FilterPicker};
use crate::view::GraphCable;
use cadence_core::rack::InPort;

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

use crate::zones::AddZoneTemplate;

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
    pub(in crate::controller) fn action(action: impl Into<SongOp>) -> Self {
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

pub(in crate::controller) type Row<T> = (T, String, String);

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

impl Picker {
    pub(super) fn present(mut self, overlays: &mut OverlayStack) -> String {
        self.list.clamp_cursor(self.list.entries.len());
        let message = self.choice_status();
        overlays.open_picker(Box::new(self));
        message
    }

    pub(in crate::controller) fn push_action(
        &mut self,
        choice: Pick,
        name: impl Into<String>,
        detail: impl Into<String>,
    ) {
        self.list.entries.push(Item {
            choice,
            name: name.into(),
            detail: detail.into(),
            current: false,
        });
    }

    pub(in crate::controller) fn choices<T: PartialEq>(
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

    pub(in crate::controller) fn actions(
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
