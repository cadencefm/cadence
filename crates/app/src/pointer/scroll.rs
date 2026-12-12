//! Selection-preserving deck and active-overlay viewport scrolling dispatch.
//!
//! Wheel and trackpad scrolling strictly pan viewport offsets (`viewport_start_step`,
//! `lane_scroll`, `pattern_step_scroll`, `pattern_pitch_scroll`, `view_start_frame`,
//! `mixer_scroll`, `mixer_detail_scroll`, per-sub-pane `bank_*_scroll`, graph/patchbay
//! scroll offsets, and independent modal `scroll_offset`s) — never mutating selection,
//! focus, active Rack module tabs, radial petals, or live audio preset previews.
use super::*;
use cadence_core::follow::FollowMode;

#[inline]
fn trunc_scroll_steps(delta: f32) -> isize {
    if !delta.is_finite() {
        0
    } else {
        delta.trunc() as isize
    }
}

#[inline]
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
    /// Smoothly pan the active modal overlay viewport (when open) or the specified `deck`'s
    /// viewport along horizontal (`delta_x`) and vertical (`delta_y`) axes without mutating
    /// selection cursors or triggering live audio previews.
    pub fn scroll_deck(&mut self, deck: DeckKind, delta_x: f32, delta_y: f32) {
        // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
        if matches!(self.overlays.top(), Some(state::ActiveOverlay::Radial(_))) {
            return;
        }

        // Smooth fractional frame panning on the Sample waveform deck when no modal sheet is open.
        if !self.has_blocking_overlay() && deck == DeckKind::Sample {
            self.scroll_sample_viewport(delta_x, delta_y);
            return;
        }

        let dx = trunc_scroll_steps(delta_x);
        let dy = trunc_scroll_steps(delta_y);
        if dx == 0 && dy == 0 {
            return;
        }
        if self.scroll_active_overlay(dx, dy) || self.has_blocking_overlay() {
            return;
        }

        match deck {
            DeckKind::Arrange => {
                let tile = self.hovered_context().and_then(|h| h.tile);
                let mut viewport = *self.workspace.score_at(tile);
                let vis_bars = viewport
                    .visible_bars(self.project().bars.get(), self.arrange_max_visible_bars());
                let pre_follow_start = if viewport.viewport_follow_cursor
                    || self.follow_mode() == FollowMode::Active
                {
                    self.score_page(&viewport, self.session.transport.step, vis_bars)
                        .start
                } else {
                    viewport.viewport_start_step
                };
                self.suspend_follow();
                viewport.viewport_start_step = pre_follow_start;
                viewport.viewport_follow_cursor = false;
                if dx != 0 {
                    let project = self.doc.project();
                    let song_bars = project.bars.get();
                    let song_steps = project.arrangement_steps().max(1);

                    let bar_map = project.bar_map();
                    let cur_start = pre_follow_start;
                    if self.workspace.arrange().view == ArrangeView::Placements {
                        let max_bar = song_bars.saturating_sub(vis_bars);
                        let cur_bar = bar_map.bar_at_step(cur_start as u64).bar.min(max_bar);
                        let next_bar = step_clamped(cur_bar, dx, max_bar + 1);
                        viewport.viewport_start_step = bar_map.bar_start(next_bar) as usize;
                    } else {
                        let spb = project.time_signature.steps_per_bar().max(1);
                        let vis_steps = (vis_bars * spb).min(song_steps).max(1);
                        let max_start = song_steps.saturating_sub(vis_steps);
                        let step_delta = dx.saturating_mul(4);
                        viewport.viewport_start_step =
                            step_clamped(cur_start.min(max_start), step_delta, max_start + 1);
                    }
                }
                if dy != 0 {
                    let groups = self.arrange_visible_groups();
                    if !groups.is_empty() {
                        let base = if viewport.lane_follow_cursor {
                            self.selected_lane()
                                .and_then(|sel| {
                                    groups.iter().position(|g| g.lane_ids.contains(&sel))
                                })
                                .unwrap_or(0)
                        } else {
                            viewport.lane_scroll
                        };
                        viewport.lane_follow_cursor = false;
                        viewport.lane_scroll = step_clamped(base, dy, groups.len());
                    }
                }
                *self.workspace.score_at_mut(tile) = viewport;
            }
            DeckKind::Pattern => {
                let tile = self.hovered_context().and_then(|h| h.tile);
                let (node, scope, len) = self.pattern_viewport_context(tile);
                let state = self.workspace.pattern_at(tile);
                let vis = self.pattern_visible_steps_for_zoom(len, state.pattern_zoom());
                let max_start = len.saturating_sub(vis);
                let pre_follow_start = if self.follow_mode() == FollowMode::Active {
                    let observed = self.session.transport.step;
                    self.playback_request_of(node, scope, observed)
                        .and_then(|req| {
                            self.session
                                .follow
                                .pattern_page_live_sized(
                                    self.doc.project(),
                                    self.doc.flags(),
                                    self.live_projection(observed),
                                    req,
                                    state.cursor,
                                    vis,
                                )
                                .ok()
                        })
                        .map_or(state.pattern_step_scroll, |page| page.start)
                } else if !state.pattern_free_pan
                    && self
                        .layout()
                        .focused()
                        .is_some_and(|d| d.kind == DeckKind::Pattern)
                    && tile.is_none_or(|id| id == self.layout().focus())
                {
                    (state.cursor / vis) * vis
                } else {
                    state.pattern_step_scroll
                }
                .min(max_start);
                self.suspend_follow();
                self.workspace.pattern_at_mut(tile).pattern_step_scroll = pre_follow_start;
                self.workspace.pattern_at_mut(tile).pattern_free_pan = true;
                if dx != 0 {
                    let stride = if vis <= 8 { 1 } else { 4 };
                    self.workspace.pattern_at_mut(tile).pattern_step_scroll =
                        step_clamped(pre_follow_start, dx.saturating_mul(stride), max_start + 1);
                }
                if dy != 0 {
                    let is_notes = node
                        .and_then(|id| self.doc.project().node_type(id).ok())
                        .is_some_and(|t| t == cadence_core::material::NodeType::Notes);
                    if is_notes {
                        self.workspace.pattern_at_mut(tile).pattern_pitch_scroll =
                            (self.workspace.pattern_at(tile).pattern_pitch_scroll + dy)
                                .clamp(-127, 127);
                    }
                }
            }
            DeckKind::Sample => {
                self.scroll_sample_viewport(delta_x, delta_y);
            }
            DeckKind::Mixer => {
                let all = self.all_racks();
                let has_master = all.last() == Some(&RackRef::Master);
                let bank_len = if has_master {
                    all.len().saturating_sub(1)
                } else {
                    all.len()
                };
                if dx != 0 && bank_len > 0 {
                    let vis = self.workspace.view().mixer_page_size.max(1);
                    let max_first = bank_len.saturating_sub(vis);
                    self.workspace.view_mut().mixer_bank_follow_selection = false;
                    self.workspace.view_mut().mixer_scroll = step_clamped(
                        self.workspace.view().mixer_scroll.min(max_first),
                        dx,
                        max_first + 1,
                    );
                }
                if dy != 0 {
                    let hovered_detail_rack = match self
                        .workspace
                        .view()
                        .hovered
                        .as_ref()
                        .and_then(|h| h.entity)
                    {
                        Some(HoveredEntity::MixerRack {
                            rack,
                            slot: Some(slot),
                        }) if !matches!(slot, MixerSlot::Fader | MixerSlot::Pan) => Some(rack),
                        Some(HoveredEntity::MixerRack { rack, .. }) => Some(rack),
                        _ => None,
                    };
                    let target_rack = hovered_detail_rack.unwrap_or(self.selected_rack());
                    let total_rows = self.mixer_detail_row_count(target_rack);
                    let vis_rows = self.workspace.view().mixer_detail_rows.max(1);
                    let max_first = total_rows.saturating_sub(vis_rows);
                    if target_rack == self.selected_rack() {
                        self.workspace.view_mut().mixer_detail_follow_selection = false;
                        self.workspace.view_mut().mixer_detail_scroll = step_clamped(
                            self.workspace.view().mixer_detail_scroll.min(max_first),
                            dy,
                            max_first + 1,
                        );
                    } else {
                        let cur = self
                            .workspace
                            .view()
                            .mixer_hovered_chip_scroll
                            .filter(|(r, _)| *r == target_rack)
                            .map_or(0, |(_, s)| s.min(max_first));
                        let next = step_clamped(cur, dy, max_first + 1);
                        self.workspace.view_mut().mixer_hovered_chip_scroll =
                            Some((target_rack, next));
                    }
                }
            }
            DeckKind::Bank => {
                let pane = match self
                    .workspace
                    .view()
                    .hovered
                    .as_ref()
                    .and_then(|h| h.entity)
                {
                    Some(
                        HoveredEntity::BankSection { .. }
                        | HoveredEntity::BankPane(BankPane::Sections),
                    ) => BankPane::Sections,
                    Some(
                        HoveredEntity::BankSlot { .. } | HoveredEntity::BankPane(BankPane::Launch),
                    ) => BankPane::Launch,
                    Some(
                        HoveredEntity::BankMaterial { .. }
                        | HoveredEntity::BankPane(BankPane::Material),
                    ) => BankPane::Material,
                    _ if self.bank_target_is_material() => BankPane::Material,
                    _ => BankPane::Launch,
                };
                match pane {
                    BankPane::Sections => {
                        let delta = if dy != 0 { dy } else { dx };
                        let sec_count = self.effective_bank_sections().len();
                        if sec_count > 0 && delta != 0 {
                            self.workspace.view_mut().bank_section_follow_active = false;
                            self.workspace.view_mut().bank_section_scroll = step_clamped(
                                self.workspace.view().bank_section_scroll,
                                delta,
                                sec_count,
                            );
                        }
                    }
                    BankPane::Launch => {
                        if dy != 0 {
                            let lane_count = self.doc.project().lanes.len();
                            if lane_count > 0 {
                                let vis_lanes = self.workspace.view().bank_lane_rows;
                                if self.workspace.view().bank_lane_follow_selection {
                                    if let Some(vis) = vis_lanes {
                                        self.workspace.view_mut().bank_lane_scroll =
                                            crate::view::mixer_detail_scroll_window(
                                                Some(self.workspace.view().bank_lane_idx),
                                                lane_count,
                                                vis.max(1),
                                                self.workspace.view().bank_lane_scroll,
                                            );
                                    }
                                    self.workspace.view_mut().bank_lane_follow_selection = false;
                                }
                                let max_scroll = match vis_lanes {
                                    Some(vis) => lane_count.saturating_sub(vis.max(1)),
                                    None => lane_count.saturating_sub(1),
                                };
                                self.workspace.view_mut().bank_lane_scroll = step_clamped(
                                    self.workspace.view().bank_lane_scroll.min(max_scroll),
                                    dy,
                                    max_scroll + 1,
                                );
                            }
                        }
                        if dx != 0 {
                            let max_launches = self
                                .doc
                                .project()
                                .lanes
                                .iter()
                                .map(|l| l.launch.len())
                                .max()
                                .unwrap_or(0);
                            if max_launches > 0 {
                                if self.workspace.view().bank_part_follow_selection {
                                    self.workspace.view_mut().bank_part_scroll =
                                        self.workspace.view().bank_launch_idx.min(max_launches - 1);
                                    self.workspace.view_mut().bank_part_follow_selection = false;
                                }
                                self.workspace.view_mut().bank_part_scroll = step_clamped(
                                    self.workspace.view().bank_part_scroll,
                                    dx,
                                    max_launches,
                                );
                            }
                        }
                    }
                    BankPane::Material => {
                        let delta = if dy != 0 { dy } else { dx };
                        let visible_nodes = self.visible_nodes();
                        let total = visible_nodes.len();
                        if total > 0 && delta != 0 {
                            let vis_mats = self.workspace.view().bank_material_rows;
                            if self.workspace.view().bank_material_follow_selection {
                                if let Some(vis) = vis_mats {
                                    let sel_idx = self.selected_node().and_then(|id| {
                                        visible_nodes.iter().position(|n| n.id == id)
                                    });
                                    self.workspace.view_mut().bank_material_scroll =
                                        crate::view::mixer_detail_scroll_window(
                                            sel_idx,
                                            total,
                                            vis.max(1),
                                            self.workspace.view().bank_material_scroll,
                                        );
                                }
                                self.workspace.view_mut().bank_material_follow_selection = false;
                            }
                            let max_scroll = match vis_mats {
                                Some(vis) => total.saturating_sub(vis.max(1)),
                                None => total.saturating_sub(1),
                            };
                            self.workspace.view_mut().bank_material_scroll = step_clamped(
                                self.workspace.view().bank_material_scroll.min(max_scroll),
                                delta,
                                max_scroll + 1,
                            );
                        }
                    }
                }
            }
            DeckKind::Graph => {
                let tile = self.hovered_context().and_then(|h| h.tile);
                let mode = self.workspace.graph_at(tile).mode();
                let lengths = self.graph_column_lengths(mode);
                self.workspace
                    .graph_at_mut(tile)
                    .current_mut()
                    .pan(dx, dy, &lengths);
            }
            DeckKind::Rack => {
                let tile = self.hovered_context().and_then(|h| h.tile);
                let Some((patch, ui)) = self.workspace.voice_viewport_mut(self.doc.project(), tile)
                else {
                    return;
                };
                let zone = patch.zones.get(patch.clamp_zone_index(ui.zone_cursor));
                let delta = if dx != 0 { dx } else { dy };
                match ui.tab {
                    RackTab::Patchbay => {
                        let Some(zone) = zone else { return };
                        let columns = crate::rack::patchbay_columns(zone);
                        if dx != 0 {
                            let current = ui.patchbay_col_scroll.unwrap_or(ui.patchbay_col);
                            ui.patchbay_col_scroll = Some(step_clamped(current, dx, columns.len()));
                        }
                        if dy != 0 {
                            let rows = columns.iter().map(Vec::len).max().unwrap_or(0);
                            let current = ui.patchbay_row_scroll.unwrap_or(ui.patchbay_row);
                            ui.patchbay_row_scroll = Some(step_clamped(current, dy, rows));
                        }
                    }
                    RackTab::Panel => {
                        let total = zone.map_or(1, |z| z.modules.len() + 1);
                        ui.strip_scroll = step_clamped(ui.strip_scroll, delta, total);
                    }
                    RackTab::Zones => {
                        ui.strip_scroll = step_clamped(ui.strip_scroll, delta, patch.zones.len());
                    }
                }
            }
            DeckKind::Macros => {
                let over_strip = matches!(
                    self.workspace
                        .view()
                        .hovered
                        .as_ref()
                        .and_then(|h| h.entity),
                    Some(HoveredEntity::MacroSlot { binding: None, .. })
                );
                let strip_dx = if dx != 0 {
                    dx
                } else if over_strip && dy != 0 {
                    dy
                } else {
                    0
                };
                if strip_dx != 0 {
                    let cur = self
                        .workspace
                        .view()
                        .macro_strip_scroll
                        .unwrap_or(self.workspace.view().macro_cursor);
                    self.workspace.view_mut().macro_strip_scroll =
                        Some(step_clamped(cur, strip_dx, MAX_PROJECT_MACROS));
                }
                if dy != 0 && (!over_strip || dx != 0) {
                    let sel = self
                        .workspace
                        .view()
                        .macro_cursor
                        .min(MAX_PROJECT_MACROS - 1) as u8;
                    let total = self
                        .doc
                        .project()
                        .macro_control(sel)
                        .map_or(0, |m| m.bindings.len());
                    if total > 0 {
                        let cur = self
                            .workspace
                            .view()
                            .macro_binding_scroll
                            .or(self.workspace.view().macro_binding_cursor)
                            .unwrap_or(0);
                        self.workspace.view_mut().macro_binding_scroll =
                            Some(step_clamped(cur, dy, total));
                    }
                }
            }
            DeckKind::Take => {
                let delta = if dx != 0 { dx } else { dy };
                let total = self.current_take().map_or(0, |t| t.bars() as usize);
                if total > 0 && delta != 0 {
                    let cur = self
                        .session
                        .takes
                        .bar_scroll_offset
                        .unwrap_or(self.session.takes.cursor_bar);
                    self.session.takes.bar_scroll_offset = Some(step_clamped(cur, delta, total));
                }
            }
            DeckKind::Midi => {
                let delta = if dy != 0 { dy } else { dx };
                if delta != 0 {
                    match self.capture.devices.tab {
                        DevicesTab::Audio => {
                            let total = AudioDeckRow::ALL.len();
                            let cur = self
                                .capture
                                .devices
                                .scroll_offset
                                .unwrap_or(self.capture.devices.cursor);
                            self.capture.devices.scroll_offset =
                                Some(step_clamped(cur, delta, total));
                        }
                        DevicesTab::Midi => {
                            let total = crate::midi::MidiDeckRow::COUNT
                                + self.effective_midi_mappings().len();
                            let cur = self
                                .capture
                                .midi
                                .scroll_offset
                                .unwrap_or(self.capture.midi.cursor);
                            self.capture.midi.scroll_offset = Some(step_clamped(cur, delta, total));
                        }
                    }
                }
            }
            DeckKind::Orbit | DeckKind::Effect | DeckKind::Output => {}
        }
    }

    fn scroll_sample_viewport(&mut self, delta_x: f32, delta_y: f32) {
        let tile = self.hovered_context().and_then(|h| h.tile);
        let Some((inst, zone, module)) = self
            .sample_target_at(tile)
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
        let zoom = self.workspace.sample_at(tile).zoom.clamp(
            crate::sample_deck::SAMPLE_ZOOM_MIN,
            crate::sample_deck::SAMPLE_ZOOM_MAX,
        );
        let min_vis = SAMPLE_MIN_VISIBLE_FRAMES.min(frames);
        let vis = ((frames as f64) / f64::from(zoom))
            .round()
            .clamp(min_vis as f64, frames as f64) as usize;
        let max_start = frames.saturating_sub(vis);
        if max_start == 0 {
            return;
        }
        let raw_pan = (vis as f32 * 0.1 * pan).round() as isize;
        let pan_frames = if pan > 0.0 {
            raw_pan.max(1)
        } else {
            raw_pan.min(-1)
        };
        let cur_start = self
            .workspace
            .sample_at(tile)
            .view_start_frame
            .min(max_start);
        self.workspace.sample_at_mut(tile).view_follow_cursor = false;
        self.workspace.sample_at_mut(tile).view_start_frame =
            step_clamped(cur_start, pan_frames, max_start + 1);
    }

    fn mixer_detail_row_count(&self, rack: RackRef) -> usize {
        let ducks = self
            .doc
            .project()
            .ducks
            .iter()
            .filter(|d| d.target == rack)
            .count();
        let (has_out, ins, snd) = match rack {
            RackRef::Master => (false, self.doc.project().master.chain.len(), 0usize),
            RackRef::Rack(id) => match self.rack(id) {
                Some(r) => (
                    r.role().can_route_to_bus(),
                    r.chain.len(),
                    self.rack_send_targets(id).len(),
                ),
                None => (false, 0, 0),
            },
        };
        ins + snd + usize::from(has_out) + ducks
    }

    fn scroll_active_overlay(&mut self, dx: isize, dy: isize) -> bool {
        let Some(top) = self.overlays.top() else {
            return false;
        };
        let delta = if dy != 0 { dy } else { dx };
        match top {
            ActiveOverlay::Radial(_) => {
                // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
            }
            ActiveOverlay::Card { kind, scroll } => {
                let count = self.card_line_count(*kind);
                self.overlays
                    .scroll_card_to(step_clamped(*scroll, delta, count));
            }
            ActiveOverlay::Settings => {
                self.overlays.settings.scroll(&self.config, delta);
            }
            ActiveOverlay::SongProperties(_) => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    let cur = sp.scroll_offset.unwrap_or(sp.cursor);
                    sp.scroll_offset = Some(step_clamped(cur, delta, SongPropRow::ALL.len()));
                }
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    let count = hub.row_count();
                    let cur = hub
                        .scroll_offset
                        .unwrap_or_else(|| hub.cursor.saturating_sub(4));
                    hub.scroll_offset = Some(step_clamped(cur, delta, count));
                }
            }
            ActiveOverlay::Browser(_) => {
                let count = self.assets.library.filtered_count();
                let lib_cursor = self.assets.library.cursor;
                if let Some(b) = self.overlays.browser_mut() {
                    let cur = b
                        .scroll_offset
                        .unwrap_or_else(|| lib_cursor.saturating_sub(4));
                    b.scroll_offset = Some(step_clamped(cur, delta, count));
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    let count = pb.visible_count();
                    pb.list.step_scroll(delta, count);
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    let count = gb.visible_count();
                    gb.list.step_scroll(delta, count);
                }
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.overlays.picker_mut() {
                    picker.scroll(delta);
                }
            }
            ActiveOverlay::Palette(_) => {
                if let Some(state) = self.overlays.palette_mut() {
                    state.list.step_scroll(delta, state.len());
                }
            }
            ActiveOverlay::Properties(_) => {
                if let Some(sheet) = self.overlays.properties_mut() {
                    let view = sheet.view(self.doc.project());
                    let cur = sheet
                        .scroll_offset
                        .unwrap_or_else(|| view.selected.unwrap_or(0).saturating_sub(3));
                    sheet.scroll_offset = Some(step_clamped(cur, delta, view.candidates.len()));
                }
            }
            ActiveOverlay::ArrangementInspect => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                let cur = self
                    .workspace
                    .arrange()
                    .inspect_scroll_offset
                    .unwrap_or_else(|| self.workspace.arrange().source_cursor.saturating_sub(3));
                self.workspace.arrange_mut().inspect_scroll_offset =
                    Some(step_clamped(cur, delta, count));
            }
            ActiveOverlay::Confirm(_)
            | ActiveOverlay::ValueInput(_)
            | ActiveOverlay::Search { .. } => {}
        }
        true
    }
}
