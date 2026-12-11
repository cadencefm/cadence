//! Overrides: nodes launched over the arrangement on the single performance clock.
//! Releasing a lane brings its arrangement back, and Keep writes an override into
//! the arrangement as one undoable edit.
use super::*;
use cadence_core::material::{ContextMode, Launchable, Node, Sheet, VoiceSlots, MAX_BARS};
use cadence_core::music::{EndRule, StepChange};
use std::collections::HashMap;

const KEYBOARD_ZOOM_FACTOR: f32 = 1.25;
pub const WHEEL_ZOOM_BASE_FACTOR: f32 = 1.15;

/// An active live override in Song mode that was kept via `Alt+c`/`Alt+C` and
/// grows bar-by-bar with the playhead as a single coalesced undo entry until
/// released or stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GrowingKeep {
    pub lane: Id,
    pub placement_id: Id,
    pub entry: Launchable,
    pub anchor: u64,
    pub start_step: u32,
    pub end_step: u32,
}

impl App {
    /// Whether any lane currently has an active node override over the arrangement.
    pub fn overriding(&self) -> bool {
        self.session.perf.overriding()
    }

    /// The song step a transport step maps to, or `None` past a continuing/stopping end.
    pub fn song_position_opt(&self, step: u64) -> Option<u64> {
        let length = self.doc.project().arrangement_steps().max(1) as u64;
        self.session.perf.timeline().song_step(step, length)
    }

    /// Authoritative observed transport step for views: live audio step while playing,
    /// or `transport.next_step` while paused so cueing/rewinding reflects immediately.
    pub(crate) fn observed_transport_step(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
    ) -> u64 {
        if snapshot.playing {
            snapshot.absolute_step
        } else {
            self.session.perf.next_step
        }
    }

    /// Continuous sub-step song position for smooth 60/120fps playheads.
    /// Returns `None` during solo audition or past a continuing/stopping end.
    pub fn song_position_smooth(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
    ) -> Option<f64> {
        if self.is_solo_auditioning() {
            return None;
        }
        let step = self.observed_transport_step(snapshot);
        let song_step = self.song_position_opt(step)?;
        let frac = if snapshot.playing {
            f64::from(snapshot.step_fraction.clamp(0.0, 0.9999))
        } else {
            0.0
        };
        Some(song_step as f64 + frac)
    }

    /// Maximum number of Arrange bars that fit within `MAX_VISIBLE_STEPS` under the project's
    /// widest active bar meter.
    pub(crate) fn arrange_max_visible_bars(&self) -> usize {
        let project = self.doc.project();
        let song_bars = project.bars.get();
        let max_bar_steps = project
            .sections
            .iter()
            .filter_map(|s| s.conductor.time_signature.map(|ts| ts.steps_per_bar()))
            .fold(project.time_signature.steps_per_bar(), usize::max)
            .max(1);
        (cadence_core::arrangement_view::MAX_VISIBLE_STEPS / max_bar_steps)
            .min(song_bars)
            .max(1)
    }

    /// Authoritative visible bar span for the Arrange deck (Placements, Overview, and Lane Roll).
    /// Base viewport (`100%`) is `song_bars.min(16)` bars at `arrange_zoom = 1.0`, scaling cleanly
    /// from `1` bar up to the song horizon (bounded by `MAX_VISIBLE_STEPS`).
    pub fn arrange_visible_bars(&self) -> usize {
        let song_bars = self.doc.project().bars.get();
        let max_visible_bars = self.arrange_max_visible_bars();
        let default_bars = song_bars.min(16).min(max_visible_bars);
        let zoom = if self.arrange_ui.zoom.is_finite() && self.arrange_ui.zoom > 0.0 {
            self.arrange_ui.zoom
        } else {
            1.0
        };
        ((default_bars as f32 / zoom).round() as usize).clamp(1, max_visible_bars)
    }

    /// Effective Score zoom factor relative to the default `song_bars.min(16)`-bar viewport.
    pub fn arrange_effective_zoom(&self) -> f32 {
        let default_bars = self.doc.project().bars.get().clamp(1, 16) as f32;
        default_bars / self.arrange_visible_bars().max(1) as f32
    }

    /// Authoritative visible step span for the Pattern deck (`4..=64` steps, bounded by node length).
    /// Base viewport (`100%`) fits one full bar in the active editing meter (at least 16 steps).
    pub fn pattern_visible_steps(&self, length: usize) -> usize {
        self.pattern_visible_steps_for_zoom(length, self.workspace.pattern_state().pattern_zoom())
    }

    /// Authoritative Pattern visible step count for an explicit per-tile zoom factor.
    pub fn pattern_visible_steps_for_zoom(&self, length: usize, raw_zoom: f32) -> usize {
        let max_steps = length.clamp(1, 64);
        let min_steps = 4usize.min(max_steps);
        let bar_steps = self.editing_time_signature().steps_per_bar().max(16);
        let default_steps = max_steps.min(bar_steps);
        let zoom = if raw_zoom.is_finite() && raw_zoom > 0.0 {
            raw_zoom
        } else {
            1.0
        };
        ((default_steps as f32 / zoom).round() as usize).clamp(min_steps, max_steps)
    }

    /// Effective Material Rack zoom factor relative to the default 1-bar viewport.
    pub fn pattern_effective_zoom(&self, length: usize) -> f32 {
        let bar_steps = self.editing_time_signature().steps_per_bar().max(16);
        let default_steps = length.clamp(1, bar_steps) as f32;
        default_steps / self.pattern_visible_steps(length).max(1) as f32
    }

    /// Zoom the focused scalable deck (`Arrange`, `Pattern`, `Sample`, `Graph`, or Rack `Patchbay`)
    /// horizontally (`direction > 0` zooms in).
    /// Guarantees every press changes the visible span monotonically until hitting bounds.
    pub fn zoom_view(&mut self, direction: i8) {
        if self.pattern_canvas_focused() {
            let length = self.current_length().max(1);
            let max_steps = length.clamp(1, 64);
            let min_steps = 4usize.min(max_steps);
            let bar_steps = self.editing_time_signature().steps_per_bar().max(16);
            let default_steps = max_steps.min(bar_steps);
            let cur_steps = self.pattern_visible_steps(length);
            let target_steps = if direction > 0 {
                ((cur_steps as f32 / KEYBOARD_ZOOM_FACTOR).round() as usize)
                    .min(cur_steps.saturating_sub(1))
                    .max(min_steps)
            } else {
                ((cur_steps as f32 * KEYBOARD_ZOOM_FACTOR).round() as usize)
                    .max(cur_steps.saturating_add(1))
                    .min(max_steps)
            };
            let min_zoom = default_steps as f32 / max_steps as f32;
            let max_zoom = default_steps as f32 / min_steps as f32;
            self.workspace.pattern_state_mut().set_pattern_zoom(
                (default_steps as f32 / target_steps as f32).clamp(min_zoom, max_zoom),
            );
            let pct = self.pattern_effective_zoom(length) * 100.0;
            let unit = if target_steps == 1 { "step" } else { "steps" };
            if target_steps == length {
                self.status =
                    format!("Material Rack zoom {pct:.0}% · full pattern ({target_steps} {unit})");
            } else {
                self.status = format!("Material Rack zoom {pct:.0}% · {target_steps} {unit}");
            }
        } else if self.arrange_canvas_focused() {
            let song_bars = self.doc.project().bars.get();
            let max_visible_bars = self.arrange_max_visible_bars();
            let default_bars = song_bars.min(16).min(max_visible_bars);
            let cur_bars = self.arrange_visible_bars();
            let target_bars = if direction > 0 {
                ((cur_bars as f32 / KEYBOARD_ZOOM_FACTOR).round() as usize)
                    .min(cur_bars.saturating_sub(1))
                    .max(1)
            } else {
                ((cur_bars as f32 * KEYBOARD_ZOOM_FACTOR).round() as usize)
                    .max(cur_bars.saturating_add(1))
                    .min(max_visible_bars)
            };
            let min_zoom = default_bars as f32 / max_visible_bars as f32;
            let max_zoom = default_bars as f32;
            self.arrange_ui.zoom =
                (default_bars as f32 / target_bars as f32).clamp(min_zoom, max_zoom);
            self.arrange_ui.page_steps = None;
            self.sync_arrange_viewport();
            let pct = self.arrange_effective_zoom() * 100.0;
            let unit = if target_bars == 1 { "bar" } else { "bars" };
            if target_bars == song_bars {
                self.status = format!("Score zoom {pct:.0}% · full song ({target_bars} {unit})");
            } else {
                self.status = format!("Score zoom {pct:.0}% · {target_bars} {unit}");
            }
        } else if self.sample_deck_focused() {
            self.zoom_sample_deck(direction);
        } else if self.focused_deck_kind() == Some(crate::layout::DeckKind::Graph) {
            let factor = if direction > 0 {
                WHEEL_ZOOM_BASE_FACTOR
            } else {
                1.0 / WHEEL_ZOOM_BASE_FACTOR
            };
            self.zoom_deck_horizontal(crate::layout::DeckKind::Graph, factor);
        } else if self.focused_deck_kind() == Some(crate::layout::DeckKind::Rack)
            && self.rack_ui().tab == crate::RackTab::Patchbay
        {
            let factor = if direction > 0 {
                WHEEL_ZOOM_BASE_FACTOR
            } else {
                1.0 / WHEEL_ZOOM_BASE_FACTOR
            };
            self.zoom_deck_horizontal(crate::layout::DeckKind::Rack, factor);
        } else {
            self.status =
                "Zoom applies to Arrange, Pattern, Sample, Graph, or Patchbay · 1, 2, 5, or G pie"
                    .into();
        }
    }

    /// Reset both horizontal and vertical zoom on the focused scalable deck back to 100%.
    pub fn zoom_view_reset(&mut self) {
        match self.focused_deck_kind() {
            Some(
                deck @ (crate::layout::DeckKind::Arrange
                | crate::layout::DeckKind::Pattern
                | crate::layout::DeckKind::Sample
                | crate::layout::DeckKind::Graph),
            ) => self.reset_deck_zoom(deck),
            Some(crate::layout::DeckKind::Rack)
                if self.rack_ui().tab == crate::RackTab::Patchbay =>
            {
                self.reset_deck_zoom(crate::layout::DeckKind::Rack);
            }
            _ => {
                self.status =
                    "Zoom applies to Arrange, Pattern, Sample, Graph, or Patchbay · 1, 2, 5, or G pie"
                        .into();
            }
        }
    }

    /// Multiply horizontal zoom on a specific scalable deck (`Arrange`, `Pattern`, `Sample`, `Graph`, `Patchbay`)
    /// by `factor`, clamping to the deck's valid zoom bounds and updating status.
    pub fn zoom_deck_horizontal(&mut self, deck: crate::layout::DeckKind, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let snap_unity = |v: f32| if (v - 1.0).abs() < 0.01 { 1.0 } else { v };
        match deck {
            crate::layout::DeckKind::Arrange => {
                let song_bars = self.doc.project().bars.get();
                let max_visible_bars = self.arrange_max_visible_bars();
                let default_bars = song_bars.min(16).min(max_visible_bars);
                let min_zoom = default_bars as f32 / max_visible_bars as f32;
                let max_zoom = default_bars as f32;
                let cur = crate::state::sanitize_zoom(self.arrange_ui.zoom, min_zoom, max_zoom);
                self.arrange_ui.zoom = snap_unity((cur * factor).clamp(min_zoom, max_zoom));
                self.arrange_ui.page_steps = None;
                let visible = self.arrange_visible_bars();
                self.sync_arrange_viewport();
                let pct = self.arrange_effective_zoom() * 100.0;
                let unit = if visible == 1 { "bar" } else { "bars" };
                self.status = if visible == song_bars {
                    format!("Score zoom {pct:.0}% · full song ({visible} {unit})")
                } else {
                    format!("Score zoom {pct:.0}% · {visible} {unit}")
                };
            }
            crate::layout::DeckKind::Pattern => {
                let length = self.current_length().max(1);
                let max_steps = length.clamp(1, 64);
                let min_steps = 4usize.min(max_steps);
                let bar_steps = self.editing_time_signature().steps_per_bar().max(16);
                let default_steps = max_steps.min(bar_steps);
                let min_zoom = default_steps as f32 / max_steps as f32;
                let max_zoom = default_steps as f32 / min_steps as f32;
                let cur = crate::state::sanitize_zoom(
                    self.workspace.pattern_state().pattern_zoom(),
                    min_zoom,
                    max_zoom,
                );
                self.workspace
                    .pattern_state_mut()
                    .set_pattern_zoom(snap_unity((cur * factor).clamp(min_zoom, max_zoom)));
                let visible = self.pattern_visible_steps(length);
                let pct = self.pattern_effective_zoom(length) * 100.0;
                let unit = if visible == 1 { "step" } else { "steps" };
                self.status = if visible == length {
                    format!("Material Rack zoom {pct:.0}% · full pattern ({visible} {unit})")
                } else {
                    format!("Material Rack zoom {pct:.0}% · {visible} {unit}")
                };
            }
            crate::layout::DeckKind::Sample => {
                let prev = crate::state::sanitize_zoom(
                    self.sample_ui.zoom,
                    crate::sample_deck::SAMPLE_ZOOM_MIN,
                    crate::sample_deck::SAMPLE_ZOOM_MAX,
                );
                let next = (prev * factor).clamp(
                    crate::sample_deck::SAMPLE_ZOOM_MIN,
                    crate::sample_deck::SAMPLE_ZOOM_MAX,
                );
                self.sample_ui.zoom = snap_unity(next);
                let frames = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                    .and_then(|(inst, zone, module)| self.loaded_sample_for(inst, zone, module))
                    .map_or(0, |s| s.frames);
                if frames > 0 {
                    let vis = ((frames as f64) / f64::from(self.sample_ui.zoom))
                        .round()
                        .clamp(
                            crate::sample_deck::SAMPLE_MIN_VISIBLE_FRAMES.min(frames) as f64,
                            frames as f64,
                        ) as usize;
                    let half = vis / 2;
                    let ideal_start = self
                        .sample_ui
                        .cursor_frame
                        .saturating_sub(half)
                        .min(frames.saturating_sub(vis));
                    let (vs, _) = crate::sample_deck::sample_deck_window(
                        self.sample_ui.cursor_frame,
                        frames,
                        self.sample_ui.zoom,
                        ideal_start,
                    );
                    self.sample_ui.view_start_frame = vs;
                }
                self.status = format!("Sample zoom {:.1}×", self.sample_ui.zoom);
            }
            crate::layout::DeckKind::Graph => {
                let prev = crate::state::sanitize_zoom(
                    self.view_state.graph_zoom,
                    crate::state::GRAPH_ZOOM_MIN,
                    crate::state::GRAPH_ZOOM_MAX,
                );
                let next = (prev * factor)
                    .clamp(crate::state::GRAPH_ZOOM_MIN, crate::state::GRAPH_ZOOM_MAX);
                self.view_state.graph_zoom = snap_unity(next);
                self.status = format!(
                    "Graph horizontal zoom {:.0}%",
                    self.view_state.graph_zoom * 100.0
                );
            }
            crate::layout::DeckKind::Rack if self.rack_ui().tab == crate::RackTab::Patchbay => {
                if self.active_voice_rack_id().is_some() {
                    let ui = self.rack_ui_mut();
                    let prev = crate::state::sanitize_zoom(
                        ui.patchbay_zoom,
                        crate::state::GRAPH_ZOOM_MIN,
                        crate::state::GRAPH_ZOOM_MAX,
                    );
                    let next = (prev * factor)
                        .clamp(crate::state::GRAPH_ZOOM_MIN, crate::state::GRAPH_ZOOM_MAX);
                    ui.patchbay_zoom = snap_unity(next);
                    let pct = ui.patchbay_zoom * 100.0;
                    self.status = format!("Patchbay horizontal zoom {pct:.0}%");
                }
            }
            _ => {
                self.status =
                    "Horizontal zoom applies to Arrange, Pattern, Sample, Graph, or Patchbay"
                        .into();
            }
        }
    }

    /// Multiply vertical zoom on a specific scalable deck (`Arrange`, `Pattern`, `Sample`, `Graph`, `Patchbay`)
    /// by `factor`, clamping cleanly to the deck's valid vertical range and updating status.
    pub fn zoom_deck_vertical(&mut self, deck: crate::layout::DeckKind, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let snap_unity = |v: f32| if (v - 1.0).abs() < 0.01 { 1.0 } else { v };
        match deck {
            crate::layout::DeckKind::Arrange => {
                let prev = crate::state::sanitize_zoom(
                    self.arrange_ui.v_zoom,
                    crate::state::ARRANGE_V_ZOOM_MIN,
                    crate::state::ARRANGE_V_ZOOM_MAX,
                );
                let next = snap_unity((prev * factor).clamp(
                    crate::state::ARRANGE_V_ZOOM_MIN,
                    crate::state::ARRANGE_V_ZOOM_MAX,
                ));
                self.arrange_ui.v_zoom = next;
                self.status = format!("Score vertical zoom {:.0}%", next * 100.0);
            }
            crate::layout::DeckKind::Pattern => {
                let prev = crate::state::sanitize_zoom(
                    self.workspace.pattern_state().pattern_v_zoom(),
                    crate::state::PATTERN_V_ZOOM_MIN,
                    crate::state::PATTERN_V_ZOOM_MAX,
                );
                let next = snap_unity((prev * factor).clamp(
                    crate::state::PATTERN_V_ZOOM_MIN,
                    crate::state::PATTERN_V_ZOOM_MAX,
                ));
                self.workspace.pattern_state_mut().set_pattern_v_zoom(next);
                if (next - 1.0).abs() <= 1e-4 {
                    self.workspace.pattern_state_mut().pattern_pitch_scroll = 0;
                    self.view_state.pattern_pitch_range_lock = None;
                }
                self.status = format!("Material Rack vertical zoom {:.0}%", next * 100.0);
            }
            crate::layout::DeckKind::Sample => {
                let prev = crate::state::sanitize_zoom(
                    self.sample_ui.v_zoom,
                    crate::state::SAMPLE_V_ZOOM_MIN,
                    crate::state::SAMPLE_V_ZOOM_MAX,
                );
                let next = snap_unity((prev * factor).clamp(
                    crate::state::SAMPLE_V_ZOOM_MIN,
                    crate::state::SAMPLE_V_ZOOM_MAX,
                ));
                self.sample_ui.v_zoom = next;
                self.status = format!("Sample amplitude zoom {:.2}×", next);
            }
            crate::layout::DeckKind::Graph => {
                let prev = crate::state::sanitize_zoom(
                    self.view_state.graph_v_zoom,
                    crate::state::GRAPH_V_ZOOM_MIN,
                    crate::state::GRAPH_V_ZOOM_MAX,
                );
                let next = snap_unity((prev * factor).clamp(
                    crate::state::GRAPH_V_ZOOM_MIN,
                    crate::state::GRAPH_V_ZOOM_MAX,
                ));
                self.view_state.graph_v_zoom = next;
                self.status = format!("Graph vertical zoom {:.0}%", next * 100.0);
            }
            crate::layout::DeckKind::Rack if self.rack_ui().tab == crate::RackTab::Patchbay => {
                if self.active_voice_rack_id().is_some() {
                    let ui = self.rack_ui_mut();
                    let prev = crate::state::sanitize_zoom(
                        ui.patchbay_v_zoom,
                        crate::state::GRAPH_V_ZOOM_MIN,
                        crate::state::GRAPH_V_ZOOM_MAX,
                    );
                    let next = snap_unity((prev * factor).clamp(
                        crate::state::GRAPH_V_ZOOM_MIN,
                        crate::state::GRAPH_V_ZOOM_MAX,
                    ));
                    ui.patchbay_v_zoom = next;
                    self.status = format!("Patchbay vertical zoom {:.0}%", next * 100.0);
                }
            }
            _ => {
                self.status =
                    "Vertical zoom applies to Arrange, Pattern, Sample, Graph, or Patchbay".into();
            }
        }
    }

    /// Reset both horizontal and vertical zoom factors on `deck` back to `1.0`.
    pub fn reset_deck_zoom(&mut self, deck: crate::layout::DeckKind) {
        match deck {
            crate::layout::DeckKind::Arrange => {
                self.arrange_ui.zoom = 1.0;
                self.arrange_ui.v_zoom = 1.0;
                self.arrange_ui.page_steps = None;
                let visible = self.arrange_visible_bars();
                self.sync_arrange_viewport();
                let song_bars = self.doc.project().bars.get();
                let unit = if visible == 1 { "bar" } else { "bars" };
                self.status = if visible == song_bars {
                    format!("Score zoom 100% · full song ({visible} {unit})")
                } else {
                    format!("Score zoom 100% · {visible} {unit}")
                };
            }
            crate::layout::DeckKind::Pattern => {
                self.workspace.pattern_state_mut().set_pattern_zoom(1.0);
                self.workspace.pattern_state_mut().set_pattern_v_zoom(1.0);
                self.workspace.pattern_state_mut().pattern_pitch_scroll = 0;
                self.view_state.pattern_pitch_range_lock = None;
                let length = self.current_length().max(1);
                let steps = self.pattern_visible_steps(length);
                let unit = if steps == 1 { "step" } else { "steps" };
                self.status = if steps == length {
                    format!("Material Rack zoom 100% · full pattern ({steps} {unit})")
                } else {
                    format!("Material Rack zoom 100% · {steps} {unit}")
                };
            }
            crate::layout::DeckKind::Sample => {
                self.zoom_sample_deck_reset();
            }
            crate::layout::DeckKind::Graph => {
                self.view_state.graph_zoom = 1.0;
                self.view_state.graph_v_zoom = 1.0;
                self.status = "Graph zoom 100%".into();
            }
            crate::layout::DeckKind::Rack if self.rack_ui().tab == crate::RackTab::Patchbay => {
                if self.active_voice_rack_id().is_some() {
                    let ui = self.rack_ui_mut();
                    ui.patchbay_zoom = 1.0;
                    ui.patchbay_v_zoom = 1.0;
                    self.status = "Patchbay zoom 100%".into();
                }
            }
            _ => {
                self.status =
                    "Zoom reset applies to Arrange, Pattern, Sample, Graph, or Patchbay".into();
            }
        }
    }

    /// The song position a transport step stands for (clamped to the last step
    /// past a continuing/stopping end when a numeric coordinate is required).
    pub fn song_position(&self, step: u64) -> u64 {
        let length = self.doc.project().arrangement_steps().max(1) as u64;
        self.session
            .perf
            .timeline()
            .song_step(step, length)
            .unwrap_or_else(|| length.saturating_sub(1))
    }

    /// The launchable nodes a lane can play, in lane order.
    pub fn lane_launchables(&self, lane: Id) -> Vec<Launchable> {
        self.lane(lane)
            .map(|l| l.launch.clone())
            .unwrap_or_default()
    }

    /// Look up one entry in a lane's launch list by zero-based index.
    pub(super) fn lane_launch_at(&self, lane: Id, index: usize) -> Result<Launchable> {
        self.lane(lane)
            .context("Lane missing")?
            .launch
            .get(index)
            .copied()
            .with_context(|| format!("No launch slot {} in this lane", index + 1))
    }

    /// The song step a lane's override is drawn from: where it landed in the
    /// current pass, or the start of the pass if it landed in an earlier one.
    pub fn override_from(&self, lane: Id) -> Option<u64> {
        let state = self.session.perf.lane_state(lane)?;
        let seg = self.session.perf.heard_segment();
        let now = self.session.perf.next_step;
        let length = self.doc.project().arrangement_steps().max(1) as u64;
        let song = seg.song_step(now, length)?;
        let floor = seg.region.map_or(0, |(start, _)| start);
        let elapsed = now.saturating_sub(state.anchor.max(seg.from));
        Some(song - elapsed.min(song.saturating_sub(floor)))
    }

    /// Launches and releases waiting to land on a lane: the song step each
    /// lands on, and the node a launch brings (`None` for a release).
    pub fn pending_on_lane(&self, lane: Id) -> Vec<(u64, Option<Id>)> {
        self.session
            .perf
            .pending
            .iter()
            .filter_map(|p| match p.change {
                cadence_core::live::Change::Launch { lane: l, entry } if l == lane => {
                    Some((self.song_position(p.at), Some(entry.node)))
                }
                cadence_core::live::Change::Release { lane: l } if l == lane => {
                    Some((self.song_position(p.at), None))
                }
                _ => None,
            })
            .collect()
    }

    /// Gestures collected while staging that act on a lane, with the song
    /// step they would land on if fired now: the node a launch brings, or
    /// `None` for a release.
    pub fn staged_on_lane(&self, lane: Id) -> Vec<(u64, Option<Id>)> {
        let project = self.doc.project();
        let Some(staging) = self.session.staging() else {
            return Vec::new();
        };
        let Ok(at) = self.session.perf.boundary(project, project.timing.launch) else {
            return Vec::new();
        };
        let song = self.song_position(at);
        staging
            .iter()
            .filter_map(|change| match change {
                cadence_core::live::StagedChange::Launch { lane: l, entry } if *l == lane => {
                    Some((song, Some(entry.node)))
                }
                cadence_core::live::StagedChange::Release { lane: l } if *l == lane => {
                    Some((song, None))
                }
                _ => None,
            })
            .collect()
    }

    /// Song step where staged changes would land if fired now, when staging is active.
    pub fn staged_boundary_step(&self) -> Option<u64> {
        self.session.staging()?;
        let project = self.doc.project();
        let at = self
            .session
            .perf
            .boundary(project, project.timing.launch)
            .ok()?;
        Some(self.song_position(at))
    }

    /// Staged mute target for `lane`, if a mute/unmute gesture is collected for it.
    pub fn staged_lane_mute(&self, lane: Id) -> Option<bool> {
        self.session.staging()?.iter().rev().find_map(|c| match c {
            cadence_core::live::StagedChange::Mute { lane: l, muted } if *l == lane => Some(*muted),
            _ => None,
        })
    }

    /// Staged solo target for `lane`, if a solo/unsolo gesture is collected for it.
    pub fn staged_lane_solo(&self, lane: Id) -> Option<bool> {
        self.session.staging()?.iter().rev().find_map(|c| match c {
            cadence_core::live::StagedChange::Solo { lane: l, solo } if *l == lane => Some(*solo),
            _ => None,
        })
    }

    /// Staged launch `Launchable` for `lane`, if one is collected.
    pub fn staged_launch_on_lane(&self, lane: Id) -> Option<Launchable> {
        self.session.staging()?.iter().rev().find_map(|c| match c {
            cadence_core::live::StagedChange::Launch { lane: l, entry } if *l == lane => {
                Some(*entry)
            }
            _ => None,
        })
    }

    /// Whether a release gesture is currently staged for `lane`.
    pub fn staged_release_on_lane(&self, lane: Id) -> bool {
        self.session.staging().is_some_and(|s| {
            s.iter()
                .any(|c| matches!(c, cadence_core::live::StagedChange::Release { lane: l } if *l == lane))
        })
    }

    /// Staged section jump target ID, if one is collected.
    pub fn staged_section(&self) -> Option<Id> {
        self.session.staging()?.iter().rev().find_map(|c| match c {
            cadence_core::live::StagedChange::JumpSection { section } => Some(*section),
            _ => None,
        })
    }

    /// Effective lane muted state accounting for any staged mute toggle on `lane`.
    pub(crate) fn effective_lane_muted(&self, lane: Id) -> bool {
        self.staged_lane_mute(lane)
            .unwrap_or_else(|| self.doc.flags().lane_muted(lane))
    }

    /// Effective lane solo state accounting for any staged solo toggle on `lane`.
    pub(crate) fn effective_lane_solo(&self, lane: Id) -> bool {
        self.staged_lane_solo(lane)
            .unwrap_or_else(|| self.doc.flags().lane_solo(lane))
    }

    /// Bars where a song edit waits to be heard.
    pub fn pending_edit_bars(&self) -> Vec<u64> {
        let bar_map = self.doc.project().bar_map();
        self.session
            .perf
            .pending
            .iter()
            .filter(|p| matches!(p.change, cadence_core::live::Change::Song { .. }))
            .map(|p| bar_map.bar_at_step(self.song_position(p.at)).bar as u64)
            .collect()
    }

    /// The song step currently being heard.
    pub fn song_step_heard(&self) -> u64 {
        self.song_position(self.session.transport.step)
    }

    /// Keep a single lane's override: in a loop it fills the region; in song mode
    /// it starts at the override's first bar and grows with the playhead until
    /// released or stopped — all inside one undoable edit.
    pub(super) fn keep_override(&mut self, lane: Id) -> Result<Outcome> {
        ensure!(
            self.session.perf.lane_state(lane).is_some(),
            "This lane plays the arrangement; launch a node to keep"
        );
        self.keep_override_lanes(&[lane])
    }

    /// Keep every active lane's override in ONE single undoable transaction.
    pub(super) fn keep_all_overrides(&mut self) -> Result<Outcome> {
        let lanes: Vec<Id> = self.session.perf.active().iter().map(|a| a.lane).collect();
        ensure!(!lanes.is_empty(), "Nothing is playing over the arrangement");
        self.keep_override_lanes(&lanes)
    }

    fn keep_override_lanes(&mut self, lanes: &[Id]) -> Result<Outcome> {
        let seg = self.session.perf.heard_segment();
        let in_song = seg.region.is_none();
        let bar_map = self.doc.project().bar_map();
        let song_len = self.doc.project().arrangement_steps().max(1) as u64;
        let max_steps = bar_map.bar_start(MAX_BARS).min(u64::from(u32::MAX)) as u32;

        // Allocate an ID pool generous enough for splits + new placements.
        let mut next_id = self.doc.fresh_ids(1)?[0];
        let mut edits = Vec::new();
        let mut max_end: u32 = song_len.min(u64::from(u32::MAX)) as u32;
        let mut new_growing = Vec::new();
        let mut summary = Vec::new();
        let mut instances = self.doc.project().instances.clone();
        let mut lifted = 0usize;

        for &lane in lanes {
            let state = *self
                .session
                .perf
                .lane_state(lane)
                .context("This lane plays the arrangement; launch a node to keep")?;
            let entry = state.entry;
            ensure!(self.node(entry.node).is_some(), "Node missing");
            let (start, end) = match seg.region {
                Some((start, len)) => (start as u32, (start + len) as u32),
                None => match seg.end {
                    EndRule::Continue => {
                        let from = bar_map.snap_bar_down(
                            seg.song_step_unbounded(state.anchor.max(seg.from))
                                .unwrap_or(0),
                        ) as u32;
                        let now = bar_map.snap_bar_up(
                            seg.song_step_unbounded(self.session.perf.next_step)
                                .unwrap_or(u64::from(from)),
                        ) as u32;
                        let min_end = bar_map.bar_at_step(u64::from(from)).end_step() as u32;
                        let end = now.max(min_end).min(max_steps);
                        ensure!(
                            from < max_steps && end > from,
                            "Override is past the {MAX_BARS}-bar arrangement limit"
                        );
                        (from, end)
                    }
                    EndRule::Loop | EndRule::Stop => {
                        let song_len_u32 = song_len.min(u64::from(max_steps)) as u32;
                        let anchor_t = state.anchor.max(seg.from);
                        if let Some(song_now) = seg.song_step(self.session.perf.next_step, song_len)
                        {
                            let elapsed = self.session.perf.next_step.saturating_sub(anchor_t);
                            let from_step = song_now - elapsed.min(song_now);
                            let from = bar_map.snap_bar_down(from_step) as u32;
                            let now_end = bar_map.snap_bar_up(song_now) as u32;
                            let min_end = bar_map.bar_at_step(u64::from(from)).end_step() as u32;
                            let end = now_end.max(min_end).min(song_len_u32);
                            (from, end)
                        } else {
                            let from_step = seg.song_step(anchor_t, song_len).unwrap_or(0);
                            let last_bar_start =
                                bar_map.bar_start(self.doc.project().bars.get().saturating_sub(1));
                            let from = bar_map.snap_bar_down(from_step).min(last_bar_start) as u32;
                            (from, song_len_u32)
                        }
                    }
                },
            };
            let lane_object = self.lane(lane).context("Lane missing")?.clone();
            let mut placements = lane_object.placements.clone();
            let (song_phase, song_offset) = match entry.phase {
                PhaseMode::Section => {
                    let origin = self
                        .doc
                        .project()
                        .instance_at(u64::from(start))
                        .map_or(0i32, |(inst, _)| inst.start_step as i32);
                    (PhaseMode::Song, entry.offset_steps - origin)
                }
                other => (other, entry.offset_steps),
            };
            let placement_id = apply_placement_span(
                &mut placements,
                Placement {
                    id: 0,
                    node: entry.node,
                    start_step: start as i32,
                    length_steps: end - start,
                    phase: song_phase,
                    offset_steps: song_offset,
                    context: ContextMode::Follow,
                    voice: VoiceSlots::default(),
                    exceptions: Vec::new(),
                },
                &mut next_id,
            );
            // Where a section plays this lane, what was kept becomes that instance's own.
            lifted += crate::sections::lift_kept_under_sections(
                self.doc.project(),
                lane,
                &mut placements,
                &mut instances,
                (start, end),
                &mut next_id,
            );
            edits.push(Edit::PutLane {
                lane: Lane {
                    placements,
                    ..lane_object.clone()
                },
            });
            max_end = max_end.max(end);
            if in_song {
                new_growing.push(GrowingKeep {
                    lane,
                    placement_id,
                    entry,
                    anchor: state.anchor,
                    start_step: start,
                    end_step: end,
                });
            }
            let node_name = self
                .node(entry.node)
                .map_or_else(|| "the node".into(), |n| n.display_name());
            let start_bar = (bar_map.bar_at_step(u64::from(start)).bar + 1) as u32;
            let end_bar = bar_map.bars_covering(u64::from(end)) as u32;
            summary.push((node_name, lane_object.name, start_bar, end_bar));
        }

        if u64::from(max_end) > song_len {
            edits.insert(
                0,
                Edit::SetBars {
                    bars: bar_map.bars_covering(u64::from(max_end)),
                },
            );
        }

        edits.extend(crate::sections::changed_instances(
            self.doc.project(),
            instances,
        ));
        let out = self.commit_transaction(edits)?;
        if in_song && self.session.perf.playing {
            self.session.takes.growing_keeps = new_growing;
            self.session.takes.growing_keep_revision = Some(self.doc.revision());
        } else {
            self.session.takes.growing_keeps.clear();
            self.session.takes.growing_keep_revision = None;
        }

        if summary.len() == 1 {
            let (node_name, lane_name, b0, b1) = &summary[0];
            self.status = if in_song && self.session.perf.playing {
                format!("Keeping {node_name} on {lane_name} from bar {b0} (growing…)")
            } else {
                format!("Kept {node_name} on {lane_name} in bars {b0}–{b1}")
            };
            if lifted > 0 {
                self.status
                    .push_str(" · as this section instance's own, over what its section plays");
            }
        } else {
            self.status = format!(
                "Kept {} lane overrides in one edit{}",
                summary.len(),
                if in_song && self.session.perf.playing {
                    " (growing…)"
                } else {
                    ""
                }
            );
        }
        Ok(out)
    }

    /// Extend any active Song-mode kept overrides bar-by-bar in place without
    /// creating extra undo entries. Returns `true` if the arrangement grew.
    pub(super) fn grow_active_keeps(&mut self) -> bool {
        if self.session.takes.growing_keeps.is_empty() {
            return false;
        }
        // Stop coalescing if the user performed any other document edit or switched to loop.
        let seg = self.session.perf.heard_segment();
        if seg.region.is_some()
            || self.session.takes.growing_keep_revision != Some(self.doc.revision())
        {
            self.session.takes.growing_keeps.clear();
            self.session.takes.growing_keep_revision = None;
            return false;
        }
        let bar_map = self.doc.project().bar_map();
        let max_steps = bar_map.bar_start(MAX_BARS).min(u64::from(u32::MAX)) as u32;
        let song_len = self.doc.project().arrangement_steps().max(1) as u64;
        let song_len_u32 = song_len.min(u64::from(max_steps)) as u32;
        let target_end_for = |keep: &GrowingKeep| -> u32 {
            match seg.end {
                EndRule::Continue => bar_map
                    .snap_bar_up(
                        seg.song_step_unbounded(self.session.perf.next_step)
                            .unwrap_or(0),
                    )
                    .min(u64::from(max_steps)) as u32,
                EndRule::Loop | EndRule::Stop => {
                    if let Some(heard) = seg.song_step(self.session.perf.next_step, song_len) {
                        let elapsed = self
                            .session
                            .perf
                            .next_step
                            .saturating_sub(keep.anchor.max(seg.from));
                        if heard >= u64::from(keep.start_step) && elapsed < song_len {
                            bar_map.snap_bar_up(heard).min(song_len) as u32
                        } else {
                            song_len_u32
                        }
                    } else {
                        song_len_u32
                    }
                }
            }
        };

        // Retain only keeps whose live override is still active and unchanged.
        self.session.takes.growing_keeps.retain(|k| {
            self.session
                .perf
                .lane_state(k.lane)
                .is_some_and(|st| st.anchor == k.anchor && st.entry == k.entry)
        });
        if self.session.takes.growing_keeps.is_empty() {
            self.session.takes.growing_keep_revision = None;
            return false;
        }

        let needs_grow = self
            .session
            .takes
            .growing_keeps
            .iter()
            .any(|k| target_end_for(k) > k.end_step);
        if !needs_grow {
            return false;
        }

        let Ok(fresh) = self.doc.fresh_ids(1) else {
            return false;
        };
        let mut next_id = fresh[0];
        let mut edits = Vec::new();
        let mut max_end = song_len_u32;
        let mut updated = Vec::new();
        let mut instances = self.doc.project().instances.clone();

        for keep in &self.session.takes.growing_keeps {
            let now_end = target_end_for(keep);
            if now_end <= keep.end_step {
                updated.push(keep.clone());
                continue;
            }
            let Some(lane_obj) = self.lane(keep.lane).cloned() else {
                continue;
            };
            let mut placements = lane_obj.placements.clone();
            // Remove the earlier version of our growing placement, then lay down the extended span
            // preserving the same placement ID cleanly.
            placements.retain(|p| p.id != keep.placement_id);
            let (song_phase, song_offset) = match keep.entry.phase {
                PhaseMode::Section => {
                    let origin = self
                        .doc
                        .project()
                        .instance_at(u64::from(keep.start_step))
                        .map_or(0i32, |(inst, _)| inst.start_step as i32);
                    (PhaseMode::Song, keep.entry.offset_steps - origin)
                }
                other => (other, keep.entry.offset_steps),
            };
            apply_placement_span_with_id(
                &mut placements,
                Placement {
                    id: keep.placement_id,
                    node: keep.entry.node,
                    start_step: keep.start_step as i32,
                    length_steps: now_end - keep.start_step,
                    phase: song_phase,
                    offset_steps: song_offset,
                    context: ContextMode::Follow,
                    voice: VoiceSlots::default(),
                    exceptions: Vec::new(),
                },
                &mut next_id,
            );
            crate::sections::lift_kept_under_sections(
                self.doc.project(),
                keep.lane,
                &mut placements,
                &mut instances,
                (keep.start_step, now_end),
                &mut next_id,
            );
            edits.push(Edit::PutLane {
                lane: Lane {
                    placements,
                    ..lane_obj
                },
            });
            max_end = max_end.max(now_end);
            let mut grown = keep.clone();
            grown.end_step = now_end;
            updated.push(grown);
        }

        if edits.is_empty() {
            return false;
        }
        edits.extend(crate::sections::changed_instances(
            self.doc.project(),
            instances,
        ));
        if u64::from(max_end) > song_len {
            edits.insert(
                0,
                Edit::SetBars {
                    bars: bar_map.bars_covering(u64::from(max_end)),
                },
            );
        }
        let Ok((next_project, compiled)) = self.doc.prepare(&edits) else {
            return false;
        };
        // Growing Keep intentionally installs in place (not via CoalesceKey) so live
        // navigation/jam keys calling `break_coalesce()` never fragment one kept passage
        // into per-bar undo snapshots; `growing_keep_revision` already stops growth on any
        // real user document edit.
        self.doc.install_in_place(next_project, compiled);
        self.session.takes.growing_keeps = updated;
        self.session.takes.growing_keep_revision = Some(self.doc.revision());
        let heard_flags = self.session.perf.heard_flags().clone();
        self.session
            .perf
            .update_heard_project(self.doc.project(), &heard_flags);
        let _ = self.refresh_audio();
        true
    }

    /// Keep an inclusive 1-based bar range `[start_bar..=end_bar]` from the active
    /// (or most recently sealed) take into the arrangement as one undoable edit:
    /// - Song-mode spans land at the song bars where they were heard.
    /// - Loop-mode spans land sequentially starting at the Arrange cursor bar.
    /// - Muted spans leave gaps.
    /// - Definitions edited mid-take are forked automatically so every kept span
    ///   retains live editable relationships reproducing what was heard.
    pub(super) fn keep_take_range(&mut self, start_bar: usize, end_bar: usize) -> Result<Outcome> {
        ensure!(
            start_bar >= 1 && end_bar >= start_bar,
            "Bar range must be 1-based with start <= end"
        );
        let take = self
            .current_take()
            .context("No take has been recorded yet")?;
        ensure!(take.steps() > 0, "Selected take range is empty");
        let take_bar_steps = take.steps_per_bar();
        let total_bars = take.bars() as usize;
        ensure!(
            start_bar <= total_bars,
            "Take only has {total_bars} bar(s); bar {start_bar} is out of range"
        );
        let clamped_end = end_bar.min(total_bars);
        let states = take.states()?;
        let initial_seg = states[0].1.timeline.unwrap_or_else(|| {
            cadence_core::timeline::Segment::new(0, 0, None, states[0].1.project.end)
        });
        let initial_bar_offset = initial_seg
            .song_step_unbounded(take.header.start_step)
            .map_or(take.header.start_step % take_bar_steps, |s| {
                s % take_bar_steps
            });
        let bar_origin = take
            .header
            .start_step
            .saturating_sub(initial_bar_offset)
            .max(initial_seg.from);
        let range_start = bar_origin + (start_bar as u64 - 1) * take_bar_steps;
        let range_end = bar_origin + clamped_end as u64 * take_bar_steps;
        ensure!(range_end > range_start, "Selected take range is empty");

        let base_project = self.doc.project().clone();
        let base_bar_map = base_project.bar_map();
        let mut resolver = KeepResolver::new(&base_project, self.doc.fresh_ids(1)?[0]);
        let mut lane_placements: HashMap<Id, Vec<Placement>> = base_project
            .lanes
            .iter()
            .map(|l| (l.id, l.placements.clone()))
            .collect();

        // Collect all bar-aligned boundaries & state change points within [range_start, range_end).
        let mut cuts = vec![range_start, range_end];
        let mut b = range_start.saturating_add(take_bar_steps);
        while b < range_end {
            cuts.push(b);
            b = b.saturating_add(take_bar_steps);
        }
        for (at, _) in &states {
            if *at > range_start && *at < range_end {
                cuts.push(*at);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();

        let mut loop_write_cursor =
            base_bar_map.snap_bar_down(u64::from(self.arrange_ui.step)) as u32;
        let max_steps = base_bar_map.bar_start(MAX_BARS).min(u64::from(u32::MAX)) as u32;
        let base_song_steps = base_project.arrangement_steps().min(u32::MAX as usize) as u32;
        let mut max_end = base_song_steps;
        let mut spans_written = 0usize;
        // What each state of the take played on each lane, sheet over sheet.
        let state_sheets: Vec<_> = states
            .iter()
            .map(|(_, state)| state.project.sheets())
            .collect();
        // Spans written from a launched node or moved to another place: where a section
        // plays the lane there, they become the instance's own.
        let mut written: Vec<(Id, u32, u32)> = Vec::new();
        let mut instances = base_project.instances.clone();

        for pair in cuts.windows(2) {
            let (seg_start, seg_end) = (pair[0], pair[1]);
            if seg_end <= seg_start {
                continue;
            }
            let st_idx = states
                .partition_point(|(from, _)| *from <= seg_start)
                .saturating_sub(1);
            let state = &states[st_idx].1;
            let seg = state.timeline.unwrap_or_else(|| {
                cadence_core::timeline::Segment::new(0, 0, None, state.project.end)
            });
            let song_len = state.project.arrangement_steps().max(1) as u64;

            let mut t0 = seg_start;
            while t0 < seg_end {
                let (heard_song_step, len, dest_start) = if seg.region.is_some() {
                    let Some(heard) = seg.song_step(t0, song_len) else {
                        break;
                    };
                    let t1 = seg
                        .pass_end(t0, song_len)
                        .filter(|&pe| pe > t0)
                        .map_or(seg_end, |pe| pe.min(seg_end));
                    let len = (t1 - t0) as u32;
                    let d = loop_write_cursor;
                    loop_write_cursor = loop_write_cursor.saturating_add(len);
                    (heard, len, d)
                } else {
                    match seg.end {
                        EndRule::Continue => {
                            if let Some(heard) = seg.song_step(t0, song_len) {
                                let len = (seg_end - t0).min(song_len - heard) as u32;
                                let dest = seg.song_step_unbounded(t0).unwrap_or(heard) as u32;
                                (heard, len, dest)
                            } else if let Some(unbounded) = seg.song_step_unbounded(t0) {
                                let len = (seg_end - t0) as u32;
                                (unbounded, len, unbounded as u32)
                            } else {
                                break;
                            }
                        }
                        EndRule::Loop | EndRule::Stop => {
                            let Some(heard) = seg.song_step(t0, song_len) else {
                                break;
                            };
                            let len = (seg_end - t0).min(song_len - heard) as u32;
                            (heard, len, heard as u32)
                        }
                    }
                };
                if len == 0 {
                    break;
                }
                ensure!(
                    dest_start.saturating_add(len) <= max_steps,
                    "Kept range exceeds the {MAX_BARS}-bar arrangement limit"
                );
                let any_solo = state
                    .project
                    .lanes
                    .iter()
                    .any(|l| state.flags.lane_solo(l.id));

                for lane in &state.project.lanes {
                    let Some(list) = lane_placements.get_mut(&lane.id) else {
                        continue;
                    };
                    let muted = state.flags.lane_muted(lane.id)
                        || (any_solo && !state.flags.lane_solo(lane.id));
                    if muted {
                        // Muted span creates a clean gap in the destination window (and emits
                        // `Item::Silence` overrides where a section plays this lane).
                        clear_placement_range(
                            list,
                            dest_start,
                            dest_start + len,
                            &mut resolver.next_id,
                        );
                        written.push((lane.id, dest_start, dest_start + len));
                        continue;
                    }

                    // Determine what played on this lane at step `t0`.
                    let active_span = if let Some(ov) =
                        state.active.iter().find(|a| a.lane == lane.id)
                    {
                        let (phase, offset) = match ov.entry.phase {
                            PhaseMode::Song => {
                                let elapsed_from_song = heard_song_step as i64 - dest_start as i64;
                                (
                                    PhaseMode::Song,
                                    ov.entry.offset_steps + elapsed_from_song as i32,
                                )
                            }
                            PhaseMode::Section => {
                                let origin = state
                                    .project
                                    .instance_at(heard_song_step)
                                    .map_or(0i64, |(inst, _)| i64::from(inst.start_step));
                                let elapsed_from_song =
                                    (heard_song_step as i64 - origin) - dest_start as i64;
                                (
                                    PhaseMode::Song,
                                    ov.entry.offset_steps + elapsed_from_song as i32,
                                )
                            }
                            PhaseMode::Restart => {
                                let elapsed = t0.saturating_sub(ov.anchor) as i32;
                                (PhaseMode::Restart, ov.entry.offset_steps + elapsed)
                            }
                        };
                        written.push((lane.id, dest_start, dest_start + len));
                        Some((
                            ov.entry.node,
                            phase,
                            offset,
                            ContextMode::Follow,
                            VoiceSlots::default(),
                            Vec::new(),
                        ))
                    } else {
                        let played = state_sheets[st_idx].at(lane.id, heard_song_step);
                        let in_place = u64::from(dest_start) == heard_song_step;
                        // What a section or one of its instances played or silenced stays where it is.
                        if in_place && played.is_some_and(|played| played.sheet != Sheet::Song) {
                            continue;
                        }
                        if !in_place && played.is_some() {
                            written.push((lane.id, dest_start, dest_start + len));
                        }
                        played.and_then(|played| played.as_play()).map(|p| {
                            let skip = (heard_song_step as i64 - i64::from(p.start_step)) as u32;
                            let (phase, offset) = match p.phase {
                                PhaseMode::Song | PhaseMode::Section => (
                                    PhaseMode::Song,
                                    p.offset_steps
                                        + (heard_song_step as i64 - dest_start as i64) as i32,
                                ),
                                PhaseMode::Restart => {
                                    (PhaseMode::Restart, p.offset_steps + skip as i32)
                                }
                            };
                            let exceptions = p
                                .exceptions
                                .iter()
                                .filter(|ex| ex.step >= skip && ex.step < skip + len)
                                .map(|ex| StepChange {
                                    step: ex.step - skip,
                                    events: ex.events.clone(),
                                })
                                .collect();
                            (p.node, phase, offset, p.context, p.voice, exceptions)
                        })
                    };

                    let Some((orig_node_id, phase, offset_steps, context, voice, exceptions)) =
                        active_span
                    else {
                        clear_placement_range(
                            list,
                            dest_start,
                            dest_start + len,
                            &mut resolver.next_id,
                        );
                        written.push((lane.id, dest_start, dest_start + len));
                        continue;
                    };

                    if state.project.node(orig_node_id).is_none() {
                        continue;
                    }
                    let resolved_node_id = resolver.resolve_node(orig_node_id, &state.project)?;
                    apply_placement_span(
                        list,
                        Placement {
                            id: 0,
                            node: resolved_node_id,
                            start_step: dest_start as i32,
                            length_steps: len,
                            phase,
                            offset_steps,
                            context,
                            voice,
                            exceptions,
                        },
                        &mut resolver.next_id,
                    );
                    coalesce_adjacent_placements(list);
                    max_end = max_end.max(dest_start + len);
                    spans_written += 1;
                }
                t0 += u64::from(len);
            }
        }

        // Coalesce adjacent written spans per lane so multi-bar muted/kept stretches over a
        // section produce single clean overrides instead of per-bar fragments.
        written.sort_unstable();
        let mut coalesced_written: Vec<(Id, u32, u32)> = Vec::with_capacity(written.len());
        for (lane, from, until) in written {
            if let Some(last) = coalesced_written
                .last_mut()
                .filter(|last| last.0 == lane && from <= last.2)
            {
                last.2 = last.2.max(until);
            } else {
                coalesced_written.push((lane, from, until));
            }
        }
        let mut lifted = 0usize;
        for (lane, from, until) in coalesced_written {
            if let Some(list) = lane_placements.get_mut(&lane) {
                lifted += crate::sections::lift_kept_under_sections(
                    &base_project,
                    lane,
                    list,
                    &mut instances,
                    (from, until),
                    &mut resolver.next_id,
                );
            }
        }
        let created_nodes = resolver.created_nodes;
        ensure!(
            spans_written > 0 || !created_nodes.is_empty() || lifted > 0,
            "No audible lane passages in take bars {start_bar}–{clamped_end}"
        );

        let mut edits = Vec::new();
        if max_end > base_song_steps {
            edits.push(Edit::SetBars {
                bars: base_bar_map.bars_covering(u64::from(max_end)),
            });
        }
        for node in created_nodes {
            edits.push(Edit::PutNode { node });
        }
        for lane in &base_project.lanes {
            if let Some(updated) = lane_placements.remove(&lane.id) {
                if updated != lane.placements {
                    edits.push(Edit::PutLane {
                        lane: Lane {
                            placements: updated,
                            ..lane.clone()
                        },
                    });
                }
            }
        }
        edits.extend(crate::sections::changed_instances(&base_project, instances));
        ensure!(
            !edits.is_empty(),
            "Arrangement already matches take bars {start_bar}–{clamped_end}"
        );
        let forks = edits
            .iter()
            .filter(|e| matches!(e, Edit::PutNode { .. }))
            .count();
        let out = self.commit_transaction(edits)?;
        self.status = if forks > 0 {
            format!(
                "Kept take bars {start_bar}–{clamped_end} (forked {forks} mid-take definition{})",
                if forks == 1 { "" } else { "s" }
            )
        } else {
            format!("Kept take bars {start_bar}–{clamped_end} into arrangement")
        };
        Ok(out)
    }
}

/// Remove or split any existing placements overlapping `[start, end)`.
pub(crate) fn clear_placement_range(
    placements: &mut Vec<Placement>,
    start: u32,
    end: u32,
    next_id: &mut Id,
) {
    let start_i = start as i32;
    let end_i = end as i32;
    let existing = std::mem::take(placements);
    for pl in existing {
        let (from, to) = (pl.start_step, pl.start_step + pl.length_steps as i32);
        if to <= start_i || from >= end_i {
            placements.push(pl);
            continue;
        }
        if from < start_i {
            placements.push(pl.trimmed(0, (start_i - from) as u32));
        }
        if to > end_i {
            let mut tail = pl.trimmed((end_i - from) as u32, (to - end_i) as u32);
            if from < start_i {
                tail.id = *next_id;
                *next_id += 1;
            }
            placements.push(tail);
        }
    }
}

/// Insert `incoming` over `[start, end)`, trimming/splitting any covered placements,
/// allocating a fresh placement ID and returning it.
fn apply_placement_span(
    placements: &mut Vec<Placement>,
    mut incoming: Placement,
    next_id: &mut Id,
) -> Id {
    let id = *next_id;
    *next_id += 1;
    incoming.id = id;
    apply_placement_span_with_id(placements, incoming, next_id);
    id
}

pub(crate) fn apply_placement_span_with_id(
    placements: &mut Vec<Placement>,
    incoming: Placement,
    next_id: &mut Id,
) {
    let start = incoming.start_step.max(0) as u32;
    let end = start + incoming.length_steps;
    clear_placement_range(placements, start, end, next_id);
    placements.push(incoming);
    placements.sort_by_key(|p| p.start_step);
}

/// Merge adjacent placements on the same lane that share identical node, phase,
/// context, voice slots, continuous offset, and have no exceptions.
fn coalesce_adjacent_placements(placements: &mut Vec<Placement>) {
    placements.sort_by_key(|p| p.start_step);
    let mut merged: Vec<Placement> = Vec::with_capacity(placements.len());
    for pl in placements.drain(..) {
        if let Some(prev) = merged.last_mut().filter(|prev| {
            prev.node == pl.node
                && prev.phase == pl.phase
                && prev.context == pl.context
                && prev.voice == pl.voice
                && prev.start_step + prev.length_steps as i32 == pl.start_step
                && prev.exceptions.is_empty()
                && pl.exceptions.is_empty()
                && match prev.phase {
                    PhaseMode::Song | PhaseMode::Section => prev.offset_steps == pl.offset_steps,
                    PhaseMode::Restart => {
                        prev.offset_steps + prev.length_steps as i32 == pl.offset_steps
                    }
                }
        }) {
            prev.length_steps += pl.length_steps;
        } else {
            merged.push(pl);
        }
    }
    *placements = merged;
}

struct KeepResolver<'a> {
    base_project: &'a Project,
    next_id: Id,
    created_nodes: Vec<Node>,
    node_fork_cache: Vec<(Id, NodeBody, Id)>,
}

impl<'a> KeepResolver<'a> {
    fn new(base_project: &'a Project, next_id: Id) -> Self {
        Self {
            base_project,
            next_id,
            created_nodes: Vec::new(),
            node_fork_cache: Vec::new(),
        }
    }

    fn resolve_node(&mut self, orig_id: Id, state_project: &Project) -> Result<Id> {
        let state_node = state_project
            .node(orig_id)
            .with_context(|| format!("Take references missing node {orig_id}"))?;
        let mut remapped: HashMap<Id, Id> = HashMap::new();
        for src in state_node.body.sources() {
            let resolved = self.resolve_node(src, state_project)?;
            remapped.insert(src, resolved);
        }
        let rewritten_body = state_node
            .body
            .remap_sources(|id| remapped.get(&id).copied().unwrap_or(id));

        if self
            .base_project
            .node(orig_id)
            .is_some_and(|n| n.body == rewritten_body)
        {
            return Ok(orig_id);
        }
        if let Some((_, _, cached)) = self
            .node_fork_cache
            .iter()
            .find(|(id, body, _)| *id == orig_id && *body == rewritten_body)
        {
            return Ok(*cached);
        }
        let id = self.next_id;
        self.next_id += 1;
        let name = state_node.name_str().map(|orig_name| {
            let base_name = format!("{orig_name} take");
            crate::unique_name(
                &base_name,
                self.base_project
                    .nodes
                    .iter()
                    .chain(self.created_nodes.iter())
                    .filter_map(|n| n.name_str()),
                Some(120),
            )
        });
        self.created_nodes.push(Node {
            id,
            name,
            body: rewritten_body.clone(),
        });
        self.node_fork_cache.push((orig_id, rewritten_body, id));
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;

    #[test]
    fn keep_override_and_grow_respect_end_rule_loop_without_extending_song() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(4).unwrap();
        project.end = EndRule::Loop;
        project.timing.launch = Boundary::Now;
        project.sections.clear();
        project.instances.clear();
        project
            .modulations
            .retain(|m| !matches!(m.target, ParamRef::Section { .. }));
        for lane in &mut project.lanes {
            lane.placements.retain(|p| p.start_step < 64);
            for p in &mut lane.placements {
                let max_len = (64 - p.start_step).max(1) as u32;
                p.length_steps = p.length_steps.min(max_len);
            }
        }
        let lane0 = project.lanes[0].id;
        let node0 = project.lanes[0].placements[0].node;
        let mut app = App::new_in_memory(project, "keep-loop.json".into()).unwrap();

        app.apply(Action::Play { playing: true }).unwrap();
        // Advance past the 4-bar song end to the start of pass 2, bar 2 (next_step = 80 -> song bar 2, step 16).
        app.advance(4 * 16 + 16);
        assert_eq!(app.session.perf.next_step, 80);

        app.apply(Action::Launch {
            lane: lane0,
            entry: Launchable::new(node0),
            at: Some(Boundary::Now),
        })
        .unwrap();
        app.advance(16); // next_step = 96 (pass 2, bar 3 = song step 32)

        app.apply(Action::KeepOverride { lane: Some(lane0) })
            .unwrap();
        assert_eq!(
            app.project().bars.get(),
            4,
            "keeping an override on pass 2 under EndRule::Loop must not extend song length"
        );
        assert_eq!(app.session.takes.growing_keeps.len(), 1);
        assert_eq!(app.session.takes.growing_keeps[0].start_step, 16);
        assert_eq!(app.session.takes.growing_keeps[0].end_step, 32);

        // Advance across the song end into pass 3: keep grows up to bar 4 (step 64) and stops.
        app.advance(48);
        assert_eq!(
            app.project().bars.get(),
            4,
            "growing keep under EndRule::Loop must never grow past the song's bar length"
        );
        assert_eq!(app.session.takes.growing_keeps[0].end_step, 64);
    }
}
