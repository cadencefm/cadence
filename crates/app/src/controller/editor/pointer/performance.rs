use super::*;

/// Performance commands dispatched through [`App::apply`].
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

impl PerformanceOp {
    pub(crate) const EXTEND_TAKE: KeyModifiers = KeyModifiers::SHIFT;

    pub(in crate::controller::editor) fn resolve(
        self,
        project: &Project,
        workspace: &mut crate::workspace::Workspace,
        input: &mut Input,
        overlays: &OverlayStack,
    ) -> Result<Reply> {
        let bank = commands::performance::PerformanceBank::new(project, input);
        Ok(match self {
            Self::BeginMacroAssignment(index) => Reply::AssignMacro(index),
            Self::JamKey(key) => {
                ensure!(
                    input.mode() == WorkspaceMode::Jam && overlays.is_empty(),
                    "Jam is inactive"
                );
                input.jam_key(
                    project,
                    KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE),
                    false,
                )?
            }
            Self::LaunchPart(slot) => Reply::LaunchPart(slot),
            Self::LaunchBankSection { index } => {
                bank.sections().nth(index).map_or(Reply::Done, |id| {
                    Reply::command(StudioCommand::JumpSection(id))
                })
            }
            Self::OpenBankSectionDetail { index } => {
                bank.sections().nth(index).map_or(Reply::Done, |id| {
                    Reply::command(StudioCommand::OpenSection(id))
                })
            }
            Self::LaunchBankSlot { lane_idx, slot_idx } => {
                let Some(slot) = workspace.focus_bank_slot(
                    project,
                    crate::workspace::BankTarget::Click {
                        lane: lane_idx,
                        slot: slot_idx,
                    },
                ) else {
                    return Ok(Reply::Done);
                };
                workspace.follow_selection(project);
                slot.entry.map_or(Reply::Done, |entry| {
                    Reply::command(Action::Launch {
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
                    return Ok(Reply::Done);
                };
                workspace.pick_bank_material();
                if open {
                    Reply::command(StudioCommand::OpenNode(id))
                } else {
                    workspace.browse_material(Some(id));
                    workspace.follow_selection(project);
                    Reply::LeaveFollow(None)
                }
            }
            Self::SelectMacro { index } => Reply::command(Cursor::Macro(index.into())),
            Self::SelectMacroBinding { index, binding } => Reply::command(Cursor::MacroBinding {
                index,
                binding: Some(binding),
            }),
            Self::ActivateMacroFocused => Reply::ActivateMacro,
            Self::SetMacroStripScroll(first) => {
                workspace.scroll_macro_strip(first);
                Reply::Done
            }
            Self::SelectTakeBar {
                bar_index,
                modifiers,
            } => Reply::command(Command::Take(TakeGesture::Select {
                bar: bar_index,
                extend: modifiers.contains(Self::EXTEND_TAKE),
            })),
            Self::MarqueeSelectTakeBars { start_bar, end_bar } => {
                Reply::command(Command::Take(TakeGesture::Range {
                    start: start_bar,
                    end: end_bar,
                }))
            }
            Self::KeepTakeSelection => Reply::KeepMarkedTake,
            Self::ToggleTakeArmed => Reply::command(Action::ToggleTakeArmed),
            Self::OpenTakeSave => Reply::command(StudioCommand::FileHub(FileHubTarget::SaveTake)),
            Self::OpenDevices(tab) => Reply::command(StudioCommand::GoDevices(tab)),
            Self::SelectDevicesTab(tab) => Reply::command(StudioCommand::SetDevicesTab(tab)),
            Self::SelectDevicesRow { row, activate } => Reply::SelectDevice {
                row: devices::Row::At(row),
                activate,
            },
        })
    }
}
