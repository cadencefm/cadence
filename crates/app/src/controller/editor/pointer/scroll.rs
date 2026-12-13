//! Selection-preserving deck and active-overlay viewport scrolling dispatch.
//!
//! Wheel and trackpad scrolling strictly pan viewport offsets (`viewport_start_step`,
//! `lane_scroll`, `pattern_step_scroll`, `pattern_pitch_scroll`, `view_start_frame`,
//! `mixer_scroll`, `mixer_detail_scroll`, per-sub-pane `bank_*_scroll`, graph/patchbay
//! scroll offsets, and independent modal `scroll_offset`s) — never mutating selection,
//! focus, active Rack module tabs, radial petals, or live audio preset previews.
use super::*;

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

impl crate::workspace::Workspace {
    pub(super) fn scroll_at(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        input: &Input,
        target: ViewportTarget,
        (delta_x, delta_y): (f32, f32),
        window: Option<crate::layout::GraphWindow>,
    ) -> Reply {
        let project = playback.document().project();
        let observed = playback.transport().step;
        let clock = playback.playback_clock(observed);
        let Some((deck, tile)) = self.resolve_viewport(target) else {
            return Reply::Done;
        };

        // Smooth fractional frame panning on the Sample waveform deck when no modal sheet is open.
        let dx = trunc_scroll_steps(delta_x);
        let dy = trunc_scroll_steps(delta_y);
        if deck != DeckKind::Sample && dx == 0 && dy == 0 {
            return Reply::Done;
        }

        match deck {
            DeckKind::Arrange => {
                let Some(viewport) = self.score_at(tile) else {
                    return Reply::Done;
                };
                let visible = viewport.visible_bars(project);
                let page = viewport.page(project, playback.follow().mode(), clock, visible);
                self.pan_score(project, tile, page, visible, dx, dy);
                return Reply::LeaveFollow(None);
            }
            DeckKind::Pattern => {
                if self.pan_material_patchbay(project, tile, dx, dy, window) || window.is_some() {
                    return Reply::Done;
                }
                let (node, context) = self.pattern_viewport_context(project, tile);
                let state = self.pattern_at(tile);
                let len = context.length().max(1);
                let meter = context.meter_at(state.position.step());
                let (vis, _) =
                    Self::pattern_window(len, meter.steps_per_bar(), state.pattern_zoom());
                let max_start = len.saturating_sub(vis);
                let pre_follow_start = if playback.follow().active() {
                    context
                        .playback_request(clock)
                        .and_then(|req| {
                            playback
                                .follow()
                                .pattern_page_live_sized(
                                    project,
                                    playback.document().flags(),
                                    playback.live_projection(observed),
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
                    && node.is_some_and(|id| matches!(project.node_type(id), Ok(NodeType::Notes)))
                {
                    dy
                } else {
                    0
                };
                if self.pan_material(tile, pre_follow_start, vis, max_start, dx, vertical) {
                    return Reply::LeaveFollow(None);
                }
            }
            DeckKind::Sample => {
                if let Some(frames) = self.sample_frames(project, assets, tile) {
                    self.pan_sample(tile, frames, delta_x, delta_y);
                }
            }
            DeckKind::Mixer => {
                self.pan_mixer(project, tile, target.mixer_strip(), dx, dy);
            }
            DeckKind::Bank => {
                let delta = if dy != 0 { dy } else { dx };
                match target
                    .bank_pane()
                    .unwrap_or_else(|| self.active_bank_pane(tile))
                {
                    BankPane::Sections => self.pan_bank_sections(
                        tile,
                        commands::performance::PerformanceBank::new(project, input)
                            .sections()
                            .len(),
                        delta,
                    ),
                    BankPane::Launch => self.pan_bank_launch(project, tile, dx, dy),
                    BankPane::Material => {
                        let bank = self
                            .lens_at(DeckKind::Bank, tile)
                            .map_or_else(|| self.bank(), |deck| &deck.state.bank);
                        let nodes = bank.query().visible_nodes(project).collect::<Vec<_>>();
                        let selected = nodes
                            .iter()
                            .position(|node| Some(node.id) == bank.selected_node());
                        self.pan_bank_material(tile, nodes.len(), selected, delta);
                    }
                }
            }
            DeckKind::Graph => {
                self.pan_graph(project, tile, dx, dy, window);
            }
            DeckKind::Rack => {
                self.pan_rack(project, tile, dx, dy, window);
            }
            DeckKind::Macros => self.pan_macros(project, tile, target.macro_strip(), dx, dy),
            DeckKind::Take => {
                return Reply::Command(Command::Take(TakeGesture::Scroll(if dx != 0 {
                    dx
                } else {
                    dy
                })))
            }
            DeckKind::Midi => return Reply::ScrollDevices(if dy != 0 { dy } else { dx }),
            DeckKind::Orbit | DeckKind::Effect | DeckKind::Output => {}
        }
        Reply::Done
    }
}

impl OverlayStack {
    pub(super) fn scroll_overlay(
        &mut self,
        document: &Document,
        workspace: &mut crate::workspace::Workspace,
        assets: &AssetCatalogs,
        config: &cadence_core::config::UserConfig,
        delta: isize,
    ) -> Reply {
        if delta == 0 {
            return Reply::Done;
        }
        let Some(top) = self.top() else {
            return Reply::Done;
        };
        match top {
            ActiveOverlay::Radial(_) => {
                // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
            }
            ActiveOverlay::Card { .. } => return Reply::Card(state::CardMove::By(delta)),
            ActiveOverlay::Settings => {
                self.scroll_settings(config, delta);
            }
            ActiveOverlay::SongProperties(_) => {
                if let Some(sp) = self.song_props_mut() {
                    sp.scroll(delta);
                }
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(hub) = self.file_hub_mut() {
                    let count = hub.row_count();
                    let cur = hub
                        .scroll_offset
                        .unwrap_or_else(|| hub.cursor.saturating_sub(4));
                    hub.scroll_offset = Some(step_clamped(cur, delta, count));
                }
            }
            ActiveOverlay::Browser(_) => {
                let count = assets.filtered_sample_count();
                let lib_cursor = assets.sample_cursor();
                if let Some(b) = self.browser_mut() {
                    let cur = b
                        .scroll_offset
                        .unwrap_or_else(|| lib_cursor.saturating_sub(4));
                    b.scroll_offset = Some(step_clamped(cur, delta, count));
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.preset_browser_mut() {
                    let count = pb.visible_count();
                    pb.list.step_scroll(delta, count);
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.groove_browser_mut() {
                    let count = gb.visible_count();
                    gb.list.step_scroll(delta, count);
                }
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.picker_mut() {
                    picker.scroll(delta);
                }
            }
            ActiveOverlay::Palette(_) => {
                if let Some(state) = self.palette_mut() {
                    state.scroll(delta);
                }
            }
            ActiveOverlay::Properties(_) => {
                if let Some(sheet) = self.properties_mut() {
                    let view = sheet.view(document.project());
                    let cur = sheet
                        .scroll_offset
                        .unwrap_or_else(|| view.selected.unwrap_or(0).saturating_sub(3));
                    sheet.scroll_offset = Some(step_clamped(cur, delta, view.candidates.len()));
                }
            }
            ActiveOverlay::ArrangementInspect => workspace.scroll_sources(document, delta),
            ActiveOverlay::Confirm(_)
            | ActiveOverlay::ValueInput(_)
            | ActiveOverlay::Search { .. } => {}
        }
        Reply::Done
    }
}
