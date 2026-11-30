//! Direct sculpting helpers called by `Mode::Edit`:
//! - 1D scalar adjustment (`handle_scalar_adjust`) with key-repeat undo coalescing
//! - vertical reordering (`reorder_focused_vertical`) for FX, Zones, Pins, Macro bindings, and Lanes
//! - universal reset-to-default (`handle_reset_focused`)
use super::*;

impl App {
    pub(crate) fn focused_effect_for_reorder(&self) -> Option<Id> {
        match self.detail {
            Detail::Effect(id) => Some(id),
            Detail::Channel(_) => self
                .control_descriptors()
                .get(self.control_cursor)
                .and_then(|c| match c.target {
                    ControlTarget::Effect(id) => Some(id),
                    _ => None,
                }),
            _ => None,
        }
    }

    /// Reorder the focused item up (`delta < 0`) or down (`delta > 0`) in its vertical list.
    pub(super) fn reorder_focused_vertical(&mut self, delta: isize) -> Result<Outcome> {
        if self.macros_focused() {
            return if self.view_state.macro_binding_cursor.is_some() {
                self.reorder_macro_binding(delta)
            } else {
                Ok(Outcome::default())
            };
        }

        if self.deck_focused() {
            return match self.detail {
                Detail::Channel(_) | Detail::Effect(_) => {
                    if let Some(fx_id) = self.focused_effect_for_reorder() {
                        return self.reorder_effect_in_channel(fx_id, delta);
                    }
                    Ok(Outcome::default())
                }
                Detail::Part(part_id) => {
                    if let Some(ControlTarget::Chain { pattern, .. }) = self
                        .control_descriptors()
                        .get(self.control_cursor)
                        .map(|c| c.target.clone())
                    {
                        if let Some(part) = self.part(part_id) {
                            let chain = self.doc.project().chain(part.pattern);
                            if let Some(index) = chain.iter().position(|&id| id == pattern) {
                                return self.apply(Action::ReorderChain {
                                    site: ChainSite::Part(part_id),
                                    index,
                                    delta: delta.clamp(-1, 1) as i8,
                                });
                            }
                        }
                    }
                    Ok(Outcome::default())
                }
                Detail::Instrument(id) if self.rack_ui.tab == RackTab::Zones => {
                    self.reorder_rack_zone(id, delta)
                }
                Detail::Instrument(id) if self.rack_ui.tab == RackTab::Panel => {
                    self.reorder_panel_pin(id, delta)
                }
                _ => Ok(Outcome::default()),
            };
        }

        if self.mixer_canvas_focused() {
            self.clamp_mixer_slot();
            if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                if let Some(fx_id) = self.mixer_focused_insert(idx) {
                    return self.reorder_effect_in_channel(fx_id, delta);
                }
            }
            return Ok(Outcome::default());
        }

        if self.bank_focused() && self.view_state.bank_mode == BankMode::Parts {
            if let Some(lane) = self
                .doc
                .project()
                .lanes
                .get(self.view_state.bank_lane_idx)
                .map(|l| l.id)
            {
                return self.reorder_lane_by(lane, delta);
            }
            return Ok(Outcome::default());
        }

        if self.arrange_canvas_focused() {
            if let Some(lane_id) = self.selected_lane {
                return self.reorder_lane_by(lane_id, delta);
            }
        }

        Ok(Outcome::default())
    }

    /// 1D scalar adjustment (`h`/`l` fine, `H`/`L` coarse in `Mode::Edit`) with key-repeat
    /// and coalesced undo across every editable deck.
    pub(super) fn handle_scalar_adjust(
        &mut self,
        direction: i8,
        coarse: bool,
        repeat: bool,
        count: usize,
    ) -> Result<Outcome> {
        if self.macros_focused() {
            return self.nudge_macro_focused(direction, coarse, repeat);
        }
        if self.graph_focused() {
            // On the Composition Graph a transform's parameter moves where it sits.
            if self.view_state.graph_mode == GraphMode::Composition {
                if let Some(crate::view::CompositionTarget::Pattern(pattern)) =
                    self.selected_composition_target()
                {
                    return self.nudge_pattern_parameter(pattern, direction, coarse, repeat);
                }
            }
            return Ok(Outcome::default());
        }
        if self.sample_deck_focused() {
            return self.nudge_sample_deck(direction, coarse, repeat);
        }
        if self.midi_focused() {
            if repeat {
                return Ok(Outcome::default());
            }
            return if self.devices.tab == DevicesTab::Audio {
                self.adjust_audio_deck_row(isize::from(direction))
            } else {
                self.adjust_midi_deck_row(isize::from(direction))
            };
        }
        if self.deck_focused() {
            if let Detail::Instrument(id) = self.detail {
                if self.rack_ui.tab == RackTab::Patchbay {
                    return self.nudge_patchbay_cable(id, direction, coarse, repeat);
                }
            }
            return self.nudge_control(direction, coarse, repeat);
        }
        if self.mixer_canvas_focused() {
            self.clamp_mixer_slot();
            return self.nudge_mixer_slot(direction, coarse, repeat);
        }
        if self.arrange_canvas_focused() && self.arrange_ui.view == ArrangeView::Placements {
            let resize = i64::from(direction) * if coarse { 16 } else { 4 };
            let Some(id) = self.selected_placement else {
                self.status = "No placement under cursor · Enter places a part".into();
                return Ok(Outcome::default());
            };
            return self.reshape_placement(id, 0, resize, repeat);
        }
        if self.pattern_canvas_focused() {
            if self.value_canvas() {
                return self.nudge_value(direction, count, coarse, repeat);
            }
            if self.can_edit_current_pattern_notes() {
                let delta = f32::from(direction) * if coarse { 0.15 } else { 0.05 };
                return self.edit_selected_voice_velocity(delta, repeat);
            }
            if self.scope == EditScope::Definition {
                if let Some(pattern) = self.selected_pattern {
                    return self.nudge_pattern_parameter(pattern, direction, coarse, repeat);
                }
            }
        }
        Ok(Outcome::default())
    }

    /// Universal reset-to-default (`Backspace` in `Mode::Edit`) for the focused scalar parameter
    /// across control decks, Mixer, Macros, Devices, Sample, and Rack Patchbay.
    pub(super) fn handle_reset_focused(&mut self) -> Result<Outcome> {
        if self.macros_focused() {
            return self.reset_macro_focused();
        }
        if self.sample_deck_focused() {
            return self.reset_sample_deck_focused();
        }
        if self.midi_focused() {
            return if self.devices.tab == DevicesTab::Audio {
                self.reset_audio_deck_row()
            } else {
                self.reset_midi_deck_row()
            };
        }
        if self.deck_focused() {
            if let Detail::Instrument(id) = self.detail {
                if self.rack_ui.tab == RackTab::Patchbay {
                    return self.reset_patchbay_cable(id);
                }
            }
            return self.reset_focused_control();
        }
        if self.mixer_canvas_focused() {
            self.clamp_mixer_slot();
            return match self.view_state.mixer_slot {
                MixerSlot::Fader => self.reset_param_default(ParamAddress::Channel {
                    channel: self.selected_channel,
                    param: ChannelParam::Gain,
                }),
                MixerSlot::Pan => self.reset_param_default(ParamAddress::Channel {
                    channel: self.selected_channel,
                    param: ChannelParam::Pan,
                }),
                MixerSlot::Send(idx) => {
                    if let Some((ch, target)) = self.mixer_focused_send(idx) {
                        self.reset_param_default(ParamAddress::Send {
                            channel: ChannelRef::Channel(ch),
                            target,
                        })
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Duck(idx) => {
                    if let Some(id) = self.mixer_focused_duck(idx) {
                        let mut duck = self
                            .doc
                            .project()
                            .ducks
                            .iter()
                            .find(|d| d.id == id)
                            .context("Duck missing")?
                            .clone();
                        duck.depth = 0.0;
                        let label = format!("Reset {} depth → 0%", duck.name);
                        self.commit(vec![Edit::PutDuck { duck }], label)
                    } else {
                        Ok(Outcome::default())
                    }
                }
                MixerSlot::Insert(_) | MixerSlot::Output => Ok(Outcome::default()),
            };
        }
        Ok(Outcome::default())
    }

    pub(super) fn nudge_mixer_slot(
        &mut self,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        match self.view_state.mixer_slot {
            MixerSlot::Fader => self.nudge_param(
                ParamAddress::Channel {
                    channel: self.selected_channel,
                    param: ChannelParam::Gain,
                },
                direction,
                coarse,
                coalesce,
            ),
            MixerSlot::Pan => self.nudge_param(
                ParamAddress::Channel {
                    channel: self.selected_channel,
                    param: ChannelParam::Pan,
                },
                direction,
                coarse,
                coalesce,
            ),
            MixerSlot::Send(idx) => {
                if let Some((ch, target)) = self.mixer_focused_send(idx) {
                    self.nudge_param(
                        ParamAddress::Send {
                            channel: ChannelRef::Channel(ch),
                            target,
                        },
                        direction,
                        coarse,
                        coalesce,
                    )
                } else {
                    Ok(Outcome::default())
                }
            }
            MixerSlot::Output => {
                if let ChannelRef::Channel(cid) = self.selected_channel {
                    self.cycle_channel_output(cid, direction)
                } else {
                    Ok(Outcome::default())
                }
            }
            MixerSlot::Duck(idx) => {
                if let Some(id) = self.mixer_focused_duck(idx) {
                    self.nudge_duck_depth(id, direction, coarse, coalesce)
                } else {
                    Ok(Outcome::default())
                }
            }
            MixerSlot::Insert(_) => Ok(Outcome::default()),
        }
    }
}
