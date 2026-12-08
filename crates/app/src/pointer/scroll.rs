//! Deck and active-overlay wheel/trackpad scrolling dispatch.
use super::*;

fn scroll_steps(delta: f32) -> isize {
    if !delta.is_finite() || delta.abs() < 1e-4 {
        0
    } else if delta > 0.0 {
        delta.round().max(1.0) as isize
    } else {
        delta.round().min(-1.0) as isize
    }
}

fn step_clamped(cur: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let max = len.saturating_sub(1);
    if delta < 0 {
        cur.saturating_sub(delta.unsigned_abs())
    } else {
        cur.saturating_add(delta as usize).min(max)
    }
}

impl App {
    /// Smoothly scroll the active modal overlay (when open) or the specified `deck` along
    /// horizontal (`delta_x`) and vertical (`delta_y`) axes.
    pub fn scroll_deck(&mut self, deck: DeckKind, delta_x: f32, delta_y: f32) {
        let dx = scroll_steps(delta_x);
        let dy = scroll_steps(delta_y);
        if dx == 0 && dy == 0 {
            return;
        }
        if self.scroll_active_overlay(dx, dy) || self.has_blocking_overlay() {
            return;
        }
        match deck {
            DeckKind::Arrange => {
                self.seed_cursor_from_playhead_for_deck(DeckKind::Arrange);
                self.suspend_follow();
                if dx != 0 {
                    let project = self.doc.project();
                    let max_step = project.arrangement_steps().saturating_sub(1) as u32;
                    if self.arrange_ui.view == ArrangeView::Placements {
                        let bar_map = project.bar_map();
                        let cur_bar = bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar;
                        let target_bar = step_clamped(cur_bar, dx, project.bars.max(1));
                        self.arrange_ui.step = (bar_map.bar_start(target_bar) as u32).min(max_step);
                    } else {
                        let step_delta = dx.saturating_mul(4);
                        self.arrange_ui.step = step_clamped(
                            self.arrange_ui.step as usize,
                            step_delta,
                            max_step as usize + 1,
                        ) as u32;
                    }
                }
                if dy != 0 {
                    let groups = self.arrange_visible_groups();
                    if !groups.is_empty() {
                        let cur = self
                            .selected_lane
                            .and_then(|sel| groups.iter().position(|g| g.lane_ids.contains(&sel)))
                            .unwrap_or(0);
                        let next = step_clamped(cur, dy, groups.len());
                        self.selected_lane = Some(groups[next].primary_lane_id);
                    }
                }
                self.select_at_cursor();
                self.sync_arrange_viewport();
            }
            DeckKind::Pattern => {
                self.seed_cursor_from_playhead_for_deck(DeckKind::Pattern);
                self.suspend_follow();
                let len = self.current_length();
                if dx != 0 && len > 0 {
                    self.cursor = step_clamped(self.cursor, dx, len);
                    self.clamp_note_voice();
                }
                if dy != 0 {
                    let is_notes = self
                        .selected_node
                        .and_then(|id| self.doc.project().node_type(id).ok())
                        .is_some_and(|t| t == cadence_core::material::NodeType::Notes);
                    if is_notes && self.view_state.pattern_v_zoom > 1.0001 {
                        self.view_state.pattern_pitch_scroll =
                            (self.view_state.pattern_pitch_scroll + dy).clamp(-127, 127);
                    } else {
                        let voices = self.current_step_voices();
                        if voices.len() > 1 {
                            self.step_note_voice(-dy, false);
                        } else if dx == 0 && len > 0 {
                            self.cursor = step_clamped(self.cursor, dy, len);
                            self.clamp_note_voice();
                        }
                    }
                }
            }
            DeckKind::Sample => {
                let Some((inst, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return;
                };
                let Some(sample) = self.loaded_sample_for(inst, zone, module) else {
                    return;
                };
                let frames = sample.frames;
                if frames == 0 {
                    return;
                }
                let pan = if delta_x.is_finite() && delta_x.abs() >= 1e-4 {
                    delta_x
                } else if delta_y.is_finite() {
                    delta_y
                } else {
                    0.0
                };
                if pan.abs() < 1e-4 {
                    return;
                }
                let zoom = self.sample_ui.zoom.clamp(
                    crate::sample_deck::SAMPLE_ZOOM_MIN,
                    crate::sample_deck::SAMPLE_ZOOM_MAX,
                );
                let min_vis = SAMPLE_MIN_VISIBLE_FRAMES.min(frames);
                let vis = ((frames as f64) / f64::from(zoom))
                    .round()
                    .clamp(min_vis as f64, frames as f64) as usize;
                let max_start = frames.saturating_sub(vis);
                if max_start == 0 {
                    let delta_frames = ((frames as f32 * 0.05 * pan).round() as isize)
                        .max(if pan > 0.0 { 1 } else { isize::MIN });
                    let step = if pan < 0.0 {
                        delta_frames.min(-1)
                    } else {
                        delta_frames.max(1)
                    };
                    self.sample_ui.cursor_frame =
                        step_clamped(self.sample_ui.cursor_frame, step, frames);
                    self.update_sample_deck_status(inst, zone, module);
                    return;
                }
                let raw_pan = (vis as f32 * 0.1 * pan).round() as isize;
                let pan_frames = if pan > 0.0 {
                    raw_pan.max(1)
                } else {
                    raw_pan.min(-1)
                };
                let cur_start = self.sample_ui.view_start_frame.min(max_start);
                let new_start = step_clamped(cur_start, pan_frames, max_start + 1);
                self.sample_ui.view_start_frame = new_start;
                let margin = (vis / 10).min(vis / 3);
                let safe_lo = new_start.saturating_add(margin).min(frames - 1);
                let safe_hi = new_start
                    .saturating_add(vis)
                    .saturating_sub(margin.saturating_add(1))
                    .max(safe_lo)
                    .min(frames - 1);
                if self.sample_ui.cursor_frame < safe_lo || self.sample_ui.cursor_frame > safe_hi {
                    self.sample_ui.cursor_frame =
                        self.sample_ui.cursor_frame.clamp(safe_lo, safe_hi);
                }
                self.update_sample_deck_status(inst, zone, module);
            }
            DeckKind::Mixer => {
                if dx != 0 {
                    let channels = self.channels();
                    if !channels.is_empty() {
                        let cur = channels
                            .iter()
                            .position(|&ch| ch == self.selected_channel)
                            .unwrap_or(0);
                        let next = step_clamped(cur, dx, channels.len());
                        self.selected_channel = channels[next];
                        self.clamp_mixer_slot();
                        self.follow_deck();
                    }
                }
                if dy != 0 {
                    self.step_mixer_slot(dy, false);
                }
            }
            DeckKind::Bank => {
                let effective_mode = match self.view_state.hovered.as_ref().and_then(|h| h.entity) {
                    Some(HoveredEntity::BankMaterial { .. }) => BankMode::Material,
                    Some(HoveredEntity::BankSlot { .. }) => BankMode::Launch,
                    _ => self.view_state.bank_mode,
                };
                match effective_mode {
                    BankMode::Launch => {
                        if dy != 0 {
                            let lane_count = self.doc.project().lanes.len();
                            if lane_count > 0 {
                                self.suspend_follow();
                                self.view_state.bank_lane_follow_selection = false;
                                self.view_state.bank_lane_scroll = step_clamped(
                                    self.view_state.bank_lane_scroll,
                                    dy,
                                    lane_count.saturating_sub(1),
                                );
                            }
                        }
                        if dx != 0 {
                            let steps = dx.unsigned_abs();
                            let dir = if dx > 0 { 1 } else { -1 };
                            for _ in 0..steps {
                                self.bank_parts_step_part(dir);
                            }
                        }
                    }
                    BankMode::Material => {
                        let delta = if dy != 0 { dy } else { dx };
                        let total = self.visible_nodes().len();
                        if total > 0 && delta != 0 {
                            self.suspend_follow();
                            self.view_state.bank_material_follow_selection = false;
                            self.view_state.bank_material_scroll = step_clamped(
                                self.view_state.bank_material_scroll,
                                delta,
                                total.saturating_sub(1),
                            );
                        }
                    }
                }
            }
            DeckKind::Graph => {
                self.graph_move_cursor(dx, dy);
            }
            DeckKind::Instrument => {
                let spot_inst = self
                    .layout
                    .find_kind(DeckKind::Instrument)
                    .and_then(|s| self.layout.deck(s))
                    .and_then(|d| match d.target {
                        crate::layout::Target::Instrument(id) => Some(id),
                        _ => None,
                    });
                let inst_id = spot_inst
                    .or_else(|| self.detail_instrument())
                    .or(self.selected_instrument);
                match self.rack_ui.tab {
                    RackTab::Patchbay => {
                        if let Some(id) = inst_id {
                            if dx != 0 {
                                self.rack_patchbay_move_col(id, dx);
                            }
                            if dy != 0 {
                                self.rack_patchbay_move_row(id, dy);
                            }
                        }
                    }
                    RackTab::Panel => {
                        if let Some(id) = inst_id {
                            if dx != 0 {
                                self.step_rack_panel_pill(id, dx);
                            }
                        }
                        if dy != 0 {
                            self.scroll_object_deck_control_cursor(DeckKind::Instrument, dy);
                        }
                    }
                    RackTab::Zones => {
                        if let Some(id) = inst_id {
                            if dx != 0 {
                                self.rack_zones_step(id, dx);
                            }
                        }
                        if dy != 0 {
                            self.scroll_object_deck_control_cursor(DeckKind::Instrument, dy);
                        }
                    }
                }
            }
            DeckKind::Effect
            | DeckKind::Placement
            | DeckKind::Section
            | DeckKind::Lane
            | DeckKind::Channel => {
                let delta = if dy != 0 { dy } else { dx };
                self.scroll_object_deck_control_cursor(deck, delta);
            }
            DeckKind::Macros => {
                if dx != 0 {
                    self.step_macro_slot(dx);
                }
                if dy != 0 {
                    self.step_macro_vertical(dy, false);
                }
            }
            DeckKind::Take => {
                let delta = if dx != 0 { dx } else { dy };
                self.take_step_bar(delta);
            }
            DeckKind::Midi => {
                let delta = if dy != 0 { dy } else { dx };
                match self.devices.tab {
                    DevicesTab::Audio => self.step_audio_deck_cursor(delta),
                    DevicesTab::Midi => self.step_midi_deck_cursor(delta),
                }
            }
            DeckKind::Output => {}
        }
    }

    fn scroll_object_deck_control_cursor(&mut self, deck: DeckKind, delta: isize) {
        if delta == 0 {
            return;
        }
        if self.focused_deck_kind() == Some(deck) {
            let count = self.control_descriptors().len();
            if count > 0 {
                self.control_cursor = step_clamped(self.control_cursor, delta, count);
            }
            return;
        }
        let Some(spot) = self.layout.find_kind(deck) else {
            return;
        };
        let Some(spot_deck) = self.layout.deck(spot).copied() else {
            return;
        };
        let detail = Self::deck_detail(&spot_deck);
        let count = self.control_descriptors_for(detail).len();
        if count > 0 {
            if let Some(d_mut) = self.layout.deck_mut(spot) {
                d_mut.state.control_cursor = step_clamped(d_mut.state.control_cursor, delta, count);
            }
        }
    }

    fn scroll_active_overlay(&mut self, dx: isize, dy: isize) -> bool {
        let Some(top) = self.overlays.top() else {
            return false;
        };
        let delta = if dy != 0 { dy } else { dx };
        match top {
            ActiveOverlay::Help => {
                let count = self.help_entry_count();
                self.help_ui.overlay_scroll =
                    step_clamped(self.help_ui.overlay_scroll, delta, count);
            }
            ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                let count = self.inspect_overlay_lines().len();
                self.help_ui.overlay_scroll =
                    step_clamped(self.help_ui.overlay_scroll, delta, count);
            }
            ActiveOverlay::Settings => {
                let count = self.settings_row_targets().len();
                self.settings_ui.cursor = step_clamped(self.settings_ui.cursor, delta, count);
            }
            ActiveOverlay::SongProperties(_) => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = step_clamped(sp.cursor, delta, SongPropRow::ALL.len());
                }
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(mut hub) = self.overlays.take_file_hub() {
                    let count = hub.row_count();
                    hub.cursor = step_clamped(hub.cursor, delta, count);
                    if hub.tab.is_list_tab() {
                        self.warm_file_hub_preview(&mut hub);
                    }
                    self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                }
            }
            ActiveOverlay::Browser(_) => {
                let _ = self.browser_move(delta);
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    let count = pb.visible_indices().len();
                    pb.list.step_cursor(delta, count);
                }
                let _ = self.apply_preset_browser_preview();
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    let count = gb.visible_indices().len();
                    gb.list.step_cursor(delta, count);
                }
                let _ = self.apply_groove_browser_preview();
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.overlays.picker_mut() {
                    picker.step_cursor(delta);
                }
            }
            ActiveOverlay::Palette(_) => {
                self.move_palette_cursor(delta);
            }
            ActiveOverlay::Radial(_) => {
                self.radial_step_cursor(delta);
            }
            ActiveOverlay::Create { .. } => {
                if let Some(c) = self.overlays.create_cursor_mut() {
                    *c = step_clamped(*c, delta, drafts::CREATE_CHOICES.len());
                }
            }
            ActiveOverlay::Tutorial => {
                self.help_ui.tutorial_step =
                    step_clamped(self.help_ui.tutorial_step, delta, TUTORIAL.len());
            }
            ActiveOverlay::ArrangementInspect => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                self.arrange_ui.source_cursor =
                    step_clamped(self.arrange_ui.source_cursor, delta, count);
            }
            ActiveOverlay::Authoring { .. } => {
                let project = self.doc.project().clone();
                if let Some(draft) = self.overlays.authoring_mut() {
                    draft.step_candidate(&project, delta);
                }
            }
            ActiveOverlay::Workflow { .. } => {
                let project = self.doc.project().clone();
                if let Some(draft) = self.overlays.workflow_mut() {
                    draft.step_candidate(&project, delta);
                }
            }
            ActiveOverlay::Confirm(_)
            | ActiveOverlay::ValueInput(_)
            | ActiveOverlay::Search { .. } => {}
        }
        true
    }
}
