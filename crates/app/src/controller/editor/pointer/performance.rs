use super::*;

/// Performance commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum PerformanceOp {
    BeginMacroAssignment(u8),
    JamKey(char),
    LaunchPart(usize),
    LaunchBankSection { index: usize },
    OpenBankSectionDetail { index: usize },
    LaunchBankSlot { lane_idx: usize, slot_idx: usize },
    SelectBankMaterial { index: usize, open: bool },
    SelectMacro { index: u8 },
    SelectMacroBinding { index: u8, binding: usize },
    ActivateMacroFocused,
    SetMacroStripScroll(usize),
    SelectTakeBar { bar_index: usize, extend_mark: bool },
    MarqueeSelectTakeBars { start_bar: usize, end_bar: usize },
    KeepTakeSelection,
    ToggleTakeArmed,
    OpenTakeSave,
    OpenDevices(DevicesTab),
    SelectDevicesTab(DevicesTab),
    SelectDevicesRow { row: usize, activate: bool },
}

impl PerformanceOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::BeginMacroAssignment(index) => {
                let out = Self::SelectMacro { index }.dispatch(app)?;
                app.set_status(format!(
                    "Drag to a dial or fader to assign M{}",
                    usize::from(index) + 1
                ));
                Ok(out)
            }
            Self::JamKey(key) => {
                ensure!(app.is_jam(), "Jam is inactive");
                app.handle_jam(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE), false)
            }
            Self::LaunchPart(slot) => {
                let lane = app.lane_layer().context("Lane layer closed")?;
                let entry = app.lane_launch_at(lane, slot)?;
                let result = app.apply(Action::Launch {
                    lane,
                    entry,
                    at: None,
                })?;
                app.editor.input.take_lane_layer();
                Ok(result)
            }
            Self::LaunchBankSection { index } => {
                if let Some(section_id) = app.effective_bank_sections().get(index).copied() {
                    app.open_section_detail(section_id, false);
                    return app.apply(Action::JumpSection {
                        section: section_id,
                        at: None,
                    });
                }
                Ok(Outcome::default())
            }
            Self::OpenBankSectionDetail { index } => {
                if let Some(section_id) = app.effective_bank_sections().get(index).copied() {
                    app.open_section_detail(section_id, true);
                }
                Ok(Outcome::default())
            }
            Self::LaunchBankSlot { lane_idx, slot_idx } => {
                let selected = app.focus_bank_part(crate::workspace::BankTarget::Click {
                    lane: lane_idx,
                    slot: slot_idx,
                });
                if let Some(crate::workspace::BankSlot {
                    lane,
                    entry: Some(entry),
                    ..
                }) = selected
                {
                    return app.apply(Action::Launch {
                        lane,
                        entry,
                        at: None,
                    });
                }
                Ok(Outcome::default())
            }
            Self::SelectBankMaterial { index, open } => {
                if let Some(node_id) = app.visible_nodes().get(index).map(|n| n.id) {
                    app.editor.workspace.pick_bank_material();
                    if open {
                        app.select_node(node_id)?;
                    } else {
                        app.select_library_node(Some(node_id));
                        app.follow_deck();
                    }
                }
                Ok(Outcome::default())
            }
            Self::SelectMacro { index } => {
                app.set_macro_slot(usize::from(index));
                Ok(Outcome::default())
            }
            Self::SelectMacroBinding { index, binding } => {
                app.editor.workspace.focus_macro(
                    app.playback.project(),
                    usize::from(index),
                    Some(binding),
                );
                Ok(Outcome::default())
            }
            Self::ActivateMacroFocused => app.activate_macro_focused(),
            Self::SetMacroStripScroll(first) => {
                app.editor.workspace.scroll_macro_strip(first);
                Ok(Outcome::default())
            }
            Self::SelectTakeBar {
                bar_index,
                extend_mark,
            } => {
                app.select_take_bar(bar_index, extend_mark);
                Ok(Outcome::default())
            }
            Self::MarqueeSelectTakeBars { start_bar, end_bar } => {
                app.select_take_range(start_bar, end_bar);
                Ok(Outcome::default())
            }
            Self::KeepTakeSelection => app.apply(Request::KeepSelectedTake),
            Self::ToggleTakeArmed => app.apply(Action::ToggleTakeArmed),
            Self::OpenTakeSave => {
                app.open_file_hub_for_take_save();
                Ok(Outcome::default())
            }
            Self::OpenDevices(tab) => {
                app.open_devices_tab(tab);
                Ok(Outcome::default())
            }
            Self::SelectDevicesTab(tab) => {
                app.select_devices_tab(tab);
                Ok(Outcome::default())
            }
            Self::SelectDevicesRow { row, activate } => app.visit_device_row(row, activate),
        }
    }
}
