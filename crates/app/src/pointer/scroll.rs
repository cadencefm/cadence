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
    /// Smoothly pan the active modal overlay viewport (when open) or the specified `deck`'s
    /// viewport along horizontal (`delta_x`) and vertical (`delta_y`) axes without mutating
    /// selection cursors or triggering live audio previews.
    pub fn scroll_deck(&mut self, deck: DeckKind, delta_x: f32, delta_y: f32) {
        let tile = self.hovered_context().and_then(|h| h.tile);
        self.scroll_at(deck, tile, delta_x, delta_y, None);
    }

    pub(super) fn scroll_at(
        &mut self,
        deck: DeckKind,
        tile: Option<TileId>,
        delta_x: f32,
        delta_y: f32,
        window: Option<crate::layout::GraphWindow>,
    ) {
        // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
        if matches!(self.overlays().top(), Some(state::ActiveOverlay::Radial(_))) {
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
                let Some(viewport) = self.workspace().score_at(tile) else {
                    return;
                };
                let visible = viewport
                    .visible_bars(self.project().bars.get(), self.arrange_max_visible_bars());
                let page = self.score_page(viewport, self.session().transport().step(), visible);
                self.suspend_follow();
                let owners = self.owners();
                owners
                    .workspace
                    .pan_score(owners.doc.project(), tile, page, visible, dx, dy);
            }
            DeckKind::Pattern => {
                let owners = self.owners();
                if owners.workspace.pan_material_patchbay(
                    owners.doc.project(),
                    tile,
                    dx,
                    dy,
                    window,
                ) || window.is_some()
                {
                    return;
                }
                let (node, scope, len) = self.pattern_viewport_context(tile);
                let state = self.workspace().pattern_at(tile);
                let meter = self.material_meter(state.material.occurrence);
                let (vis, _) =
                    Self::pattern_window(len, meter.steps_per_bar(), state.pattern_zoom());
                let max_start = len.saturating_sub(vis);
                let pre_follow_start = if self.follow_mode() == FollowMode::Active {
                    let observed = self.session().transport().step();
                    self.playback_request_of(node, scope, observed)
                        .and_then(|req| {
                            self.session()
                                .follow()
                                .pattern_page_live_sized(
                                    self.doc().project(),
                                    self.doc().flags(),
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
                if self.workspace_mut().pan_material(
                    tile,
                    pre_follow_start,
                    vis,
                    max_start,
                    dx,
                    vertical,
                ) {
                    self.suspend_follow();
                }
            }
            DeckKind::Sample => {
                self.scroll_sample_viewport(delta_x, delta_y);
            }
            DeckKind::Mixer => {
                let owners = self.owners();
                owners
                    .workspace
                    .pan_mixer(owners.doc.project(), tile, dx, dy);
            }
            DeckKind::Bank => {
                let delta = if dy != 0 { dy } else { dx };
                match self.workspace().bank_pane_at(tile) {
                    BankPane::Sections => {
                        let sections = self.effective_bank_sections().len();
                        self.workspace_mut()
                            .pan_bank_sections(tile, sections, delta)
                    }
                    BankPane::Launch => {
                        let owners = self.owners();
                        owners
                            .workspace
                            .pan_bank_launch(owners.doc.project(), tile, dx, dy)
                    }
                    BankPane::Material => {
                        let bank = self
                            .workspace()
                            .lens_at(DeckKind::Bank, tile)
                            .map_or_else(|| self.bank_ui(), |deck| &deck.state.bank);
                        let focused = tile.is_none_or(|id| id == self.layout().focus());
                        let nodes = self.bank_visible_nodes(bank, focused);
                        let selected = nodes
                            .iter()
                            .position(|node| Some(node.id) == bank.selected_node());
                        let nodes = nodes.len();
                        self.workspace_mut()
                            .pan_bank_material(tile, nodes, selected, delta);
                    }
                }
            }
            DeckKind::Graph => {
                let owners = self.owners();
                owners
                    .workspace
                    .pan_graph(owners.doc.project(), tile, dx, dy, window);
            }
            DeckKind::Rack => {
                let owners = self.owners();
                owners
                    .workspace
                    .pan_rack(owners.doc.project(), tile, dx, dy, window);
            }
            DeckKind::Macros => {
                let owners = self.owners();
                owners.workspace.pan_macros(owners.doc.project(), dx, dy)
            }
            DeckKind::Take => {
                let delta = if dx != 0 { dx } else { dy };
                let total = self.take_bar_count();
                if total > 0 && delta != 0 {
                    let cur = self
                        .session()
                        .takes()
                        .bar_scroll_offset
                        .unwrap_or(self.session().takes().cursor_bar);
                    self.session_mut()
                        .set_take_scroll(Some(step_clamped(cur, delta, total)));
                }
            }
            DeckKind::Midi => {
                let delta = if dy != 0 { dy } else { dx };
                if delta != 0 {
                    match self.capture().devices().tab {
                        DevicesTab::Audio => self.capture_mut().scroll_audio_rows(delta),
                        DevicesTab::Midi => {
                            let mappings = self.effective_midi_mappings().len();
                            self.capture_mut().scroll_midi_rows(delta, mappings);
                        }
                    }
                }
            }
            DeckKind::Orbit | DeckKind::Effect | DeckKind::Output => {}
        }
    }

    fn scroll_sample_viewport(&mut self, delta_x: f32, delta_y: f32) {
        let tile = self.hovered_context().and_then(|h| h.tile);
        let Some((rack, zone, module)) = self.sample_target_at(tile) else {
            return;
        };
        if let Some(sample) = self.loaded_sample_for(rack, zone, module) {
            self.workspace_mut()
                .pan_sample(tile, sample.frames, delta_x, delta_y);
        }
    }

    fn scroll_active_overlay(&mut self, dx: isize, dy: isize) -> bool {
        let Some(top) = self.overlays().top() else {
            return false;
        };
        let delta = if dy != 0 { dy } else { dx };
        match top {
            ActiveOverlay::Radial(_) => {
                // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
            }
            ActiveOverlay::Card { .. } => self.navigate_card(state::CardMove::By(delta)),
            ActiveOverlay::Settings => {
                let owners = self.owners();
                owners
                    .overlays
                    .scroll_settings(owners.preferences.get(), delta);
            }
            ActiveOverlay::SongProperties(_) => {
                if let Some(sp) = self.overlays_mut().song_props_mut() {
                    let cur = sp.scroll_offset.unwrap_or(sp.cursor);
                    sp.scroll_offset = Some(step_clamped(cur, delta, SongPropRow::ALL.len()));
                }
            }
            ActiveOverlay::FileHub(_) => {
                let depth = self.config().export_depth;
                if let Some(hub) = self.overlays_mut().file_hub_mut() {
                    let count = hub.row_count(depth);
                    let cur = hub
                        .scroll_offset
                        .unwrap_or_else(|| hub.cursor.saturating_sub(4));
                    hub.scroll_offset = Some(step_clamped(cur, delta, count));
                }
            }
            ActiveOverlay::Browser(_) => {
                let count = self.assets().filtered_sample_count();
                let lib_cursor = self.assets().sample_cursor();
                if let Some(b) = self.overlays_mut().browser_mut() {
                    let cur = b
                        .scroll_offset
                        .unwrap_or_else(|| lib_cursor.saturating_sub(4));
                    b.scroll_offset = Some(step_clamped(cur, delta, count));
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays_mut().preset_browser_mut() {
                    let count = pb.visible_count();
                    pb.list.step_scroll(delta, count);
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays_mut().groove_browser_mut() {
                    let count = gb.visible_count();
                    gb.list.step_scroll(delta, count);
                }
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.overlays_mut().picker_mut() {
                    picker.scroll(delta);
                }
            }
            ActiveOverlay::Palette(_) => {
                if let Some(state) = self.overlays_mut().palette_mut() {
                    state.list.step_scroll(delta, state.len());
                }
            }
            ActiveOverlay::Properties(_) => {
                let owners = self.owners();
                if let Some(sheet) = owners.overlays.properties_mut() {
                    let view = sheet.view(owners.doc.project());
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
                    .workspace()
                    .arrange()
                    .inspect_scroll_offset
                    .unwrap_or_else(|| self.workspace().arrange().source_cursor.saturating_sub(3));
                self.workspace_mut()
                    .scroll_inspection(Some(step_clamped(cur, delta, count)));
            }
            ActiveOverlay::Confirm(_)
            | ActiveOverlay::ValueInput(_)
            | ActiveOverlay::Search { .. } => {}
        }
        true
    }
}
