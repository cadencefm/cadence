use super::*;

/// Performance commands dispatched through [`App::pointer_performance`].
#[derive(Clone, Debug, PartialEq)]
pub enum PerformanceOp {
    BeginMacroAssignment(u8),
    JamKey(char),
    LaunchPart(usize),
    LaunchBankSection {
        index: usize,
    },
    OpenBankSectionDetail {
        index: usize,
    },
    LaunchBankSlot {
        lane_idx: usize,
        slot_idx: usize,
    },
    SelectBankMaterial {
        index: usize,
        open: bool,
    },
    SelectMacro {
        index: u8,
    },
    SelectMacroBinding {
        index: u8,
        binding: usize,
    },
    ActivateMacroFocused,
    SetMacroStripScroll(usize),
    SelectTakeBar {
        bar_index: usize,
        modifiers: KeyModifiers,
    },
    MarqueeSelectTakeBars {
        start_bar: usize,
        end_bar: usize,
    },
    KeepTakeSelection,
    ToggleTakeArmed,
    OpenTakeSave,
    OpenDevices(DevicesTab),
    SelectDevicesTab(DevicesTab),
    SelectDevicesRow {
        row: usize,
        activate: bool,
    },
}

/// Typed outcome of resolving a performance/bank/macro/takes/devices pointer operation.
pub(in crate::controller) enum PerformanceOutcome {
    Done,
    LeaveFollow(Option<String>),
    AssignMacro(u8),
    Jam(super::super::input::jam::JamOutcome),
    LaunchPart(usize),
    JumpSection(Id),
    OpenSection(Id),
    OpenNode(Id),
    Live(LiveOp),
    Cursor(Cursor),
    ActivateMacro,
    KeepMarkedTake,
    SaveTake,
    OpenDevices(DevicesTab),
    SetDevicesTab(DevicesTab),
    SelectDevice { row: devices::Row, activate: bool },
}

impl PerformanceOp {
    pub(crate) const EXTEND_TAKE: KeyModifiers = KeyModifiers::SHIFT;

    pub(in crate::controller) fn resolve(
        self,
        project: &Project,
        workspace: &mut crate::workspace::Workspace,
        input: &mut Input,
        overlays: &OverlayStack,
    ) -> Result<PerformanceOutcome> {
        let bank = commands::performance::PerformanceBank::new(project, input);
        Ok(match self {
            Self::BeginMacroAssignment(index) => PerformanceOutcome::AssignMacro(index),
            Self::JamKey(key) => {
                ensure!(
                    input.mode() == WorkspaceMode::Jam && overlays.is_empty(),
                    "Jam is inactive"
                );
                PerformanceOutcome::Jam(input.jam_key(
                    project,
                    KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE),
                    false,
                )?)
            }
            Self::LaunchPart(slot) => PerformanceOutcome::LaunchPart(slot),
            Self::LaunchBankSection { index } => bank
                .sections()
                .nth(index)
                .map_or(PerformanceOutcome::Done, PerformanceOutcome::JumpSection),
            Self::OpenBankSectionDetail { index } => bank
                .sections()
                .nth(index)
                .map_or(PerformanceOutcome::Done, PerformanceOutcome::OpenSection),
            Self::LaunchBankSlot { lane_idx, slot_idx } => {
                let Some(slot) = workspace.focus_bank_slot(
                    project,
                    crate::workspace::BankTarget::Click {
                        lane: lane_idx,
                        slot: slot_idx,
                    },
                ) else {
                    return Ok(PerformanceOutcome::Done);
                };
                workspace.follow_selection(project);
                slot.entry.map_or(PerformanceOutcome::Done, |entry| {
                    PerformanceOutcome::Live(LiveOp::Launch {
                        lane: slot.lane,
                        entry,
                        at: None,
                    })
                })
            }
            Self::SelectBankMaterial { index, open } => {
                let query = overlays
                    .search_query()
                    .unwrap_or_else(|| workspace.bank().query());
                let Some(id) = query.visible_nodes(project).nth(index).map(|node| node.id) else {
                    return Ok(PerformanceOutcome::Done);
                };
                workspace.pick_bank_material();
                if open {
                    PerformanceOutcome::OpenNode(id)
                } else {
                    workspace.browse_material(Some(id));
                    workspace.follow_selection(project);
                    PerformanceOutcome::LeaveFollow(None)
                }
            }
            Self::SelectMacro { index } => PerformanceOutcome::Cursor(Cursor::Macro(index.into())),
            Self::SelectMacroBinding { index, binding } => {
                PerformanceOutcome::Cursor(Cursor::MacroBinding {
                    index,
                    binding: Some(binding),
                })
            }
            Self::ActivateMacroFocused => PerformanceOutcome::ActivateMacro,
            Self::SetMacroStripScroll(first) => {
                workspace.scroll_macro_strip(first);
                PerformanceOutcome::Done
            }
            Self::SelectTakeBar {
                bar_index,
                modifiers,
            } => PerformanceOutcome::Live(LiveOp::Take(TakeGesture::Select {
                bar: bar_index,
                extend: modifiers.contains(Self::EXTEND_TAKE),
            })),
            Self::MarqueeSelectTakeBars { start_bar, end_bar } => {
                PerformanceOutcome::Live(LiveOp::Take(TakeGesture::Range {
                    start: start_bar,
                    end: end_bar,
                }))
            }
            Self::KeepTakeSelection => PerformanceOutcome::KeepMarkedTake,
            Self::ToggleTakeArmed => PerformanceOutcome::Live(LiveOp::toggle_take_armed()),
            Self::OpenTakeSave => PerformanceOutcome::SaveTake,
            Self::OpenDevices(tab) => PerformanceOutcome::OpenDevices(tab),
            Self::SelectDevicesTab(tab) => PerformanceOutcome::SetDevicesTab(tab),
            Self::SelectDevicesRow { row, activate } => PerformanceOutcome::SelectDevice {
                row: devices::Row::At(row),
                activate,
            },
        })
    }
}
