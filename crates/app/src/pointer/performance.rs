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
    OpenDevices(DevicesTab),
    SelectDevicesTab(DevicesTab),
    SelectDevicesRow { row: usize, activate: bool },
}

impl PerformanceOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::BeginMacroAssignment(index) => {
                let out = Self::SelectMacro { index }.dispatch(app)?;
                app.status = format!(
                    "Drag to a dial or fader to assign M{}",
                    usize::from(index) + 1
                );
                Ok(out)
            }
            Self::JamKey(key) => {
                ensure!(app.is_jam(), "Jam is inactive");
                app.handle_jam(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE), false)
            }
            Self::LaunchPart(slot) => {
                let lane = app.lane_layer().context("Lane layer closed")?;
                let entry = app.lane_launch_at(lane, slot)?;
                let result = app.launch(lane, entry, None)?;
                app.input.lane_layer = None;
                Ok(result)
            }
            Self::LaunchBankSection { index } => {
                if let Some(section_id) = app.effective_bank_sections().get(index).copied() {
                    app.open_section_detail(section_id, false);
                    let key_hint = app.section_key_char(section_id);
                    return app.trigger_section_jump_by_id(section_id, key_hint);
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
                let Some((lane_id, entry)) = app
                    .doc
                    .project()
                    .lanes
                    .get(lane_idx)
                    .map(|lane| (lane.id, lane.launch.get(slot_idx).copied()))
                else {
                    return Ok(Outcome::default());
                };
                app.workspace.view_mut().bank_lane_follow_selection = false;
                app.select_bank_slot(lane_idx, slot_idx);
                if let Some(entry) = entry {
                    return app.launch(lane_id, entry, None);
                }
                Ok(Outcome::default())
            }
            Self::SelectBankMaterial { index, open } => {
                app.workspace.view_mut().bank_material_active = true;
                app.workspace.view_mut().bank_material_follow_selection = false;
                if let Some(node_id) = app.visible_nodes().get(index).map(|n| n.id) {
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
                let slot = usize::from(index).min(MAX_PROJECT_MACROS - 1);
                app.workspace.view_mut().macro_cursor = slot;
                let count = app
                    .doc
                    .project()
                    .macro_control(slot as u8)
                    .map_or(0, |m| m.bindings.len());
                app.workspace.view_mut().macro_binding_cursor =
                    (count > 0).then(|| binding.min(count - 1));
                Ok(Outcome::default())
            }
            Self::ActivateMacroFocused => app.activate_macro_focused(),
            Self::SetMacroStripScroll(first) => {
                app.workspace.view_mut().macro_strip_scroll =
                    Some(first.min(cadence_core::macros::MAX_PROJECT_MACROS.saturating_sub(1)));
                Ok(Outcome::default())
            }
            Self::SelectTakeBar {
                bar_index,
                extend_mark,
            } => {
                let total_bars = app.current_take().map_or(0, |t| t.bars() as usize);
                app.session
                    .takes
                    .select_bar(bar_index, extend_mark, total_bars);
                Ok(Outcome::default())
            }
            Self::MarqueeSelectTakeBars { start_bar, end_bar } => {
                let total_bars = app.current_take().map_or(0, |t| t.bars() as usize);
                if let Some((b0, b1)) = app
                    .session
                    .takes
                    .select_range(start_bar, end_bar, total_bars)
                {
                    let count = b1 - b0 + 1;
                    app.status = format!(
                        "Selected {count} take bar{} ({}–{})",
                        if count == 1 { "" } else { "s" },
                        b0 + 1,
                        b1 + 1
                    );
                }
                Ok(Outcome::default())
            }
            Self::KeepTakeSelection => app.keep_take_selection(),
            Self::ToggleTakeArmed => app.toggle_take_armed(),
            Self::OpenDevices(tab) => {
                app.open_devices_tab(tab);
                Ok(Outcome::default())
            }
            Self::SelectDevicesTab(tab) => {
                app.select_devices_tab(tab);
                Ok(Outcome::default())
            }
            Self::SelectDevicesRow { row, activate } => match app.capture.devices.tab {
                DevicesTab::Audio => {
                    let total = AudioDeckRow::ALL.len();
                    if row >= total {
                        return Ok(Outcome::default());
                    }
                    app.capture.devices.cursor = row;
                    if activate {
                        app.activate_audio_deck_row()
                    } else {
                        Ok(Outcome::default())
                    }
                }
                DevicesTab::Midi => {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + app.effective_midi_mappings().len();
                    if row >= total {
                        return Ok(Outcome::default());
                    }
                    app.capture.midi.cursor = row;
                    if activate {
                        app.activate_midi_deck_row()
                    } else {
                        Ok(Outcome::default())
                    }
                }
            },
        }
    }
}
