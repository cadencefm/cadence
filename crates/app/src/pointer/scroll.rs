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
    cur.saturating_add_signed(delta).min(len.saturating_sub(1))
}

impl App {
    pub(super) fn scroll_at(
        &mut self,
        target: ViewportTarget,
        delta_x: f32,
        delta_y: f32,
        window: Option<crate::layout::GraphWindow>,
    ) {
        let Some((deck, tile)) = self.workspace.resolve_viewport(target) else {
            return;
        };

        // Smooth fractional frame panning on the Sample waveform deck when no modal sheet is open.
        let dx = trunc_scroll_steps(delta_x);
        let dy = trunc_scroll_steps(delta_y);
        if deck != DeckKind::Sample && dx == 0 && dy == 0 {
            return;
        }

        match deck {
            DeckKind::Arrange => {
                let Some(viewport) = self.workspace.score_at(tile) else {
                    return;
                };
                let visible = viewport
                    .visible_bars(self.project().bars.get(), self.arrange_max_visible_bars());
                let page = self.score_page(viewport, self.session.transport().step, visible);
                self.suspend_follow();
                self.workspace
                    .pan_score(self.doc.project(), tile, page, visible, dx, dy);
            }
            DeckKind::Pattern => {
                if self
                    .workspace
                    .pan_material_patchbay(self.doc.project(), tile, dx, dy, window)
                    || window.is_some()
                {
                    return;
                }
                let (node, scope, len, meter) = self.pattern_viewport_context(tile);
                let state = self.workspace.pattern_at(tile);
                let (vis, _) =
                    Self::pattern_window(len, meter.steps_per_bar(), state.pattern_zoom());
                let max_start = len.saturating_sub(vis);
                let pre_follow_start = if self.follow_mode() == FollowMode::Active {
                    let observed = self.session.transport().step;
                    self.playback_request_of(node, scope, observed)
                        .and_then(|req| {
                            self.session
                                .follow()
                                .pattern_page_live_sized(
                                    self.doc.project(),
                                    self.doc.flags(),
                                    self.live_projection(observed),
                                    req,
                                    state.position.step(),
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
                    (state.position.step() / vis) * vis
                } else {
                    state.pattern_step_scroll
                }
                .min(max_start);
                let vertical = if dy != 0
                    && node.is_some_and(|id| {
                        matches!(self.project().node_type(id), Ok(NodeType::Notes))
                    }) {
                    dy
                } else {
                    0
                };
                if self
                    .workspace
                    .pan_material(tile, pre_follow_start, vis, max_start, dx, vertical)
                {
                    self.suspend_follow();
                }
            }
            DeckKind::Sample => {
                self.scroll_sample_viewport(tile, delta_x, delta_y);
            }
            DeckKind::Mixer => {
                self.workspace
                    .pan_mixer(self.doc.project(), tile, target.mixer_strip(), dx, dy);
            }
            DeckKind::Bank => {
                let delta = if dy != 0 { dy } else { dx };
                match target
                    .bank_pane()
                    .unwrap_or_else(|| self.workspace.active_bank_pane(tile))
                {
                    BankPane::Sections => self.workspace.pan_bank_sections(
                        tile,
                        self.effective_bank_sections().len(),
                        delta,
                    ),
                    BankPane::Launch => {
                        self.workspace
                            .pan_bank_launch(self.doc.project(), tile, dx, dy)
                    }
                    BankPane::Material => {
                        let bank = self
                            .workspace
                            .lens_at(DeckKind::Bank, tile)
                            .map_or_else(|| self.bank_ui(), |deck| &deck.state.bank);
                        let focused = tile.is_none_or(|id| id == self.layout().focus());
                        let nodes = self.bank_visible_nodes(bank, focused);
                        let selected = nodes
                            .iter()
                            .position(|node| Some(node.id) == bank.selected_node());
                        self.workspace
                            .pan_bank_material(tile, nodes.len(), selected, delta);
                    }
                }
            }
            DeckKind::Graph => {
                self.workspace
                    .pan_graph(self.doc.project(), tile, dx, dy, window);
            }
            DeckKind::Rack => {
                self.workspace
                    .pan_rack(self.doc.project(), tile, dx, dy, window);
            }
            DeckKind::Macros => {
                self.workspace
                    .pan_macros(self.doc.project(), tile, target.macro_strip(), dx, dy)
            }
            DeckKind::Take => {
                let delta = if dx != 0 { dx } else { dy };
                let total = self.take_bar_count();
                if total > 0 && delta != 0 {
                    let cur = self
                        .session
                        .takes()
                        .bar_scroll_offset
                        .unwrap_or(self.session.takes().cursor_bar);
                    self.session
                        .set_take_scroll(Some(step_clamped(cur, delta, total)));
                }
            }
            DeckKind::Midi => {
                let delta = if dy != 0 { dy } else { dx };
                if delta != 0 {
                    match self.capture.devices().tab {
                        DevicesTab::Audio => self.capture.scroll_audio_rows(delta),
                        DevicesTab::Midi => {
                            self.capture
                                .scroll_midi_rows(delta, self.effective_midi_mappings().len());
                        }
                    }
                }
            }
            DeckKind::Orbit | DeckKind::Effect | DeckKind::Output => {}
        }
    }

    fn scroll_sample_viewport(&mut self, tile: Option<TileId>, delta_x: f32, delta_y: f32) {
        let Some((rack, zone, module)) = self.sample_target_at(tile) else {
            return;
        };
        if let Some(sample) = self.loaded_sample_for(rack, zone, module) {
            self.workspace
                .pan_sample(tile, sample.frames, delta_x, delta_y);
        }
    }

    pub(super) fn scroll_overlay(&mut self, delta: isize) {
        if delta == 0 {
            return;
        }
        let Some(top) = self.overlays.top() else {
            return;
        };
        match top {
            ActiveOverlay::Radial(_) => {
                // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
            }
            ActiveOverlay::Card { .. } => self.navigate_card(state::CardMove::By(delta)),
            ActiveOverlay::Settings => {
                self.overlays.scroll_settings(self.preferences.get(), delta);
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
                let count = self.assets.filtered_sample_count();
                let lib_cursor = self.assets.sample_cursor();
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
                self.workspace
                    .scroll_inspection(Some(step_clamped(cur, delta, count)));
            }
            ActiveOverlay::Confirm(_)
            | ActiveOverlay::ValueInput(_)
            | ActiveOverlay::Search { .. } => {}
        }
    }
}
