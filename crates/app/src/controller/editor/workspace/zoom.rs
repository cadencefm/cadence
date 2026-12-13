//! Shared scale and framing policy for keyboard, pointer and palette navigation.
use crate::{
    layout::{self, DeckKind, TileId},
    pointer::{TimeAnchor, ViewportTarget},
    state, AssetCatalogs, Playback, Project,
};
use cadence_core::material::Id;

pub const WHEEL_ZOOM_BASE_FACTOR: f32 = 1.15;
const KEYBOARD_ZOOM_FACTOR: f32 = 1.25;
const SAMPLE_KEYBOARD_FACTOR: f32 = 1.5;
const ZOOM_TARGETS: &str =
    "Zoom applies to Arrange, Pattern, Sample, Graph, Mixer, Bank, Macros, or Patchbay";

#[derive(Debug, Clone, Copy)]
pub(crate) enum Zoom {
    In,
    Out,
    Scale(f32, Option<TimeAnchor>),
    Fit,
    Reset,
}

impl Zoom {
    pub(super) fn factor(self, step: f32) -> f32 {
        match self {
            Self::In => step,
            Self::Out => step.recip(),
            Self::Scale(factor, _) => factor,
            Self::Fit | Self::Reset => 1.0,
        }
    }
}

/// Scaling the cards and rows keeps text at the chosen UI scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListZoom {
    horizontal: f32,
    vertical: f32,
}

impl Default for ListZoom {
    fn default() -> Self {
        Self {
            horizontal: 1.0,
            vertical: 1.0,
        }
    }
}

impl ListZoom {
    pub fn horizontal(self) -> f32 {
        self.horizontal
    }
    pub fn vertical(self) -> f32 {
        self.vertical
    }

    pub(super) fn apply(&mut self, change: ZoomChange) -> f32 {
        // Smallest labels and single-line controls must still fit their cards.
        const MIN: f32 = 0.8;
        const MAX: f32 = 2.5;
        match change {
            ZoomChange::Horizontal(Zoom::Fit | Zoom::Reset) => {
                *self = Self::default();
                self.horizontal
            }
            ZoomChange::Horizontal(change) => {
                self.horizontal = state::scaled_zoom(
                    self.horizontal,
                    change.factor(KEYBOARD_ZOOM_FACTOR),
                    MIN,
                    MAX,
                );
                self.horizontal
            }
            ZoomChange::Vertical(factor) => {
                self.vertical = state::scaled_zoom(self.vertical, factor, MIN, MAX);
                self.vertical
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ZoomChange {
    Horizontal(Zoom),
    Vertical(f32),
}

impl ZoomChange {
    pub(super) fn fits(self) -> bool {
        matches!(self, Self::Horizontal(Zoom::Fit))
    }
}

/// Keyboard increments move at least one visible division. Continuous
/// gestures retain fractional zoom between whole-bar or whole-step changes.
struct Span {
    min: usize,
    base: usize,
    max: usize,
}

impl Span {
    const SCORE_BARS: usize = 16;
    fn score(bars: usize, limit: usize) -> Self {
        Self {
            min: 1,
            base: bars.min(Self::SCORE_BARS).min(limit),
            max: limit,
        }
    }

    fn pattern(length: usize, bar_steps: usize) -> Self {
        // Combining periods can produce a repeat longer than any possible song.
        let max = length.clamp(1, cadence_core::material::MAX_SONG_STEPS);
        Self {
            min: 1,
            base: max.min(bar_steps.max(16)),
            max,
        }
    }

    fn visible(&self, zoom: f32) -> usize {
        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        ((self.base as f32 / zoom).round() as usize).clamp(self.min, self.max)
    }

    fn apply(&self, scale: f32, change: Zoom) -> f32 {
        let base = self.base as f32;
        let visible = self.visible(scale);
        let target = match change {
            Zoom::In => ((visible as f32 / KEYBOARD_ZOOM_FACTOR).round() as usize)
                .min(visible.saturating_sub(1))
                .max(self.min),
            Zoom::Out => ((visible as f32 * KEYBOARD_ZOOM_FACTOR).round() as usize)
                .max(visible.saturating_add(1))
                .min(self.max),
            Zoom::Scale(f, _) => {
                return state::scaled_zoom(scale, f, base / self.max as f32, base / self.min as f32)
            }
            Zoom::Fit if visible < self.max => self.max,
            Zoom::Fit | Zoom::Reset => return 1.0,
        };
        base / target as f32
    }
}

fn zoom_percent(percent: f32) -> String {
    if percent >= 10.0 || percent.fract() == 0.0 {
        format!("{percent:.0}%")
    } else {
        format!("{percent:.2}%")
    }
}

impl crate::view::PatternDeckView {
    pub fn zoom_label(&self) -> String {
        zoom_percent(self.zoom * 100.0)
    }
}

fn zoom_label(lens: &str, percent: f32, visible: usize, unit: &str, full: Option<&str>) -> String {
    let percent = zoom_percent(percent);
    match full {
        Some(name) => format!("{lens} zoom {percent} · full {name} ({visible} {unit})"),
        None => format!("{lens} zoom {percent} · {visible} {unit}"),
    }
}

impl layout::ScoreLensState {
    pub fn visible_bars(&self, project: &crate::Project) -> usize {
        Self::span(project).visible(self.zoom)
    }

    pub(crate) fn effective_zoom(bars: usize, visible: usize) -> f32 {
        bars.clamp(1, Span::SCORE_BARS) as f32 / visible.max(1) as f32
    }

    /// Bound visible bars using the widest meter anywhere in the score.
    fn span(project: &crate::Project) -> Span {
        let song_bars = project.bars.get();
        let max_bar_steps = project
            .sections
            .iter()
            .filter_map(|s| s.conductor.time_signature.map(|ts| ts.steps_per_bar()))
            .fold(project.time_signature.steps_per_bar(), usize::max)
            .max(1);
        let limit = (cadence_core::arrangement_view::MAX_VISIBLE_STEPS / max_bar_steps)
            .min(song_bars)
            .max(1);
        Span::score(song_bars, limit)
    }
}

impl crate::workspace::Workspace {
    /// Follow the active material insertion point or a manually panned window.
    pub fn material_page(
        &self,
        playback: &crate::Playback,
        observed: u64,
    ) -> anyhow::Result<cadence_core::follow::FollowPage> {
        let project = playback.document().project();
        let context = self.material_context(project);
        let length = context.length().max(1);
        let state = self.pattern_state();
        let cursor = state.position.step();
        let (visible, _) = Self::pattern_window(
            length,
            context.meter_at(cursor).steps_per_bar(),
            state.pattern_zoom(),
        );
        let (_, page) = context.following(playback, observed, cursor, visible)?;
        Ok(state.page_for_material(
            length,
            visible,
            page,
            true,
            false,
            playback.follow().active(),
        ))
    }

    pub fn pattern_window(length: usize, bar_steps: usize, zoom: f32) -> (usize, f32) {
        let span = Span::pattern(length, bar_steps);
        let visible = span.visible(zoom);
        (visible, span.base as f32 / visible as f32)
    }

    pub(crate) fn pattern_viewport_context<'a>(
        &self,
        project: &'a Project,
        tile: Option<TileId>,
    ) -> (Option<Id>, super::MaterialContext<'a>) {
        let node = self
            .lens_at(DeckKind::Pattern, tile)
            .and_then(|deck| match deck.target {
                layout::Target::Node(id) => Some(id),
                _ => None,
            })
            .or_else(|| self.selection().node());
        let state = self.pattern_at(tile);
        (
            node,
            self.material_context_for(
                project,
                node,
                state.material.step_scope(),
                Some(&state.material),
            ),
        )
    }

    pub(in crate::controller::editor) fn sample_frames(
        &self,
        project: &Project,
        assets: &AssetCatalogs,
        tile: Option<TileId>,
    ) -> Option<usize> {
        let (rack, zone, module) = self.sample_target_at(project, tile)?;
        assets
            .resolved()
            .sample(cadence_core::rack::module_sample_key(rack, zone, module))
            .map(|sample| sample.frames)
    }

    pub(in crate::controller::editor) fn zoom_at(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        target: ViewportTarget,
        change: ZoomChange,
    ) -> Option<String> {
        let (deck, tile) = self.resolve_viewport(target)?;
        let project = playback.document().project();
        use ZoomChange::{Horizontal, Vertical};
        let axis = match change {
            Horizontal(Zoom::Scale(factor, _)) | Vertical(factor)
                if !factor.is_finite() || factor <= 0.0 =>
            {
                return None
            }
            Horizontal(_) => "horizontal",
            Vertical(_) => "vertical",
        };
        let graph_change = || match change {
            Horizontal(zoom) => zoom.into(),
            Vertical(factor) => super::GraphZoom::Vertical(factor),
        };
        let percent = |name: &str, scale: f32| format!("{name} {axis} zoom {:.0}%", scale * 100.0);
        let label = match deck {
            DeckKind::Arrange => {
                let viewport = self.score_at_mut(tile)?;
                match change {
                    Horizontal(zoom) => {
                        let span = layout::ScoreLensState::span(project);
                        viewport.zoom = span.apply(viewport.zoom, zoom);
                        if matches!(zoom, Zoom::Fit | Zoom::Reset) {
                            viewport.v_zoom = 1.0;
                        }
                        viewport.page_steps = None;
                        let visible = span.visible(viewport.zoom);
                        let clock = playback.playback_clock(playback.transport().step);
                        viewport.viewport_start_step = viewport
                            .page(project, playback.follow().mode(), clock, visible)
                            .start;
                        let bars = project.bars.get();
                        let scale = layout::ScoreLensState::effective_zoom(bars, visible);
                        zoom_label(
                            "Score",
                            scale * 100.,
                            visible,
                            if visible == 1 { "bar" } else { "bars" },
                            (visible == bars).then_some("song"),
                        )
                    }
                    Vertical(factor) => {
                        viewport.v_zoom = state::scaled_zoom(
                            viewport.v_zoom,
                            factor,
                            state::ARRANGE_V_ZOOM_MIN,
                            state::ARRANGE_V_ZOOM_MAX,
                        );
                        percent("Score", viewport.v_zoom)
                    }
                }
            }
            DeckKind::Pattern => {
                if let Some(scale) = self
                    .material_viewport_mut(tile)?
                    .material
                    .zoom_patchbay(graph_change())
                {
                    return Some(percent("Patchbay", scale));
                }
                match change {
                    Horizontal(zoom) => {
                        let (_, context) = self.pattern_viewport_context(project, tile);
                        let length = context.length().max(1);
                        let viewport = self.material_viewport_mut(tile)?;
                        let meter = context.meter_at(viewport.position.step());
                        let span = Span::pattern(length, meter.steps_per_bar());
                        let scale = span.apply(viewport.pattern_zoom(), zoom);
                        let visible = span.visible(scale);
                        viewport.set_pattern_zoom(scale);
                        match zoom {
                            Zoom::Fit | Zoom::Reset => {
                                viewport.set_pattern_v_zoom(1.0);
                                viewport.pattern_pitch_scroll = 0;
                                viewport.pattern_free_pan = false;
                                viewport.pattern_step_scroll = (viewport.position.step() / visible
                                    * visible)
                                    .min(length.saturating_sub(visible));
                                viewport.position.clear_pitch_lock();
                            }
                            Zoom::Scale(_, Some(anchor)) if !playback.follow().active() => {
                                viewport.pattern_step_scroll = anchor.origin(visible, length);
                                viewport.pattern_free_pan = true;
                            }
                            _ => {
                                viewport.pattern_step_scroll = viewport
                                    .pattern_step_scroll
                                    .min(length.saturating_sub(visible))
                            }
                        }
                        let pct = 100.0 * span.base as f32 / visible as f32;
                        zoom_label(
                            "Material Rack",
                            pct,
                            visible,
                            if visible == 1 { "step" } else { "steps" },
                            (visible == length).then_some("pattern"),
                        )
                    }
                    Vertical(factor) => {
                        let viewport = self.material_viewport_mut(tile)?;
                        let scale = state::scaled_zoom(
                            viewport.pattern_v_zoom(),
                            factor,
                            state::PATTERN_V_ZOOM_MIN,
                            state::PATTERN_V_ZOOM_MAX,
                        );
                        viewport.set_pattern_v_zoom(scale);
                        if (scale - 1.0).abs() <= 1e-4 {
                            viewport.pattern_pitch_scroll = 0;
                            viewport.position.clear_pitch_lock();
                        }
                        percent("Material Rack", scale)
                    }
                }
            }
            DeckKind::Sample => match change {
                Horizontal(zoom) => {
                    let adjustment = match zoom {
                        Zoom::Fit | Zoom::Reset => super::SampleZoom::Fit,
                        _ => super::SampleZoom::Scale {
                            factor: zoom.factor(SAMPLE_KEYBOARD_FACTOR),
                            frames: self.sample_frames(project, assets, tile).unwrap_or(0),
                        },
                    };
                    format!("Sample zoom {:.1}×", self.zoom_sample(tile, adjustment)?)
                }
                Vertical(factor) => format!(
                    "Sample amplitude zoom {:.2}×",
                    self.zoom_sample(tile, super::SampleZoom::Amplitude(factor))?
                ),
            },
            DeckKind::Graph => percent("Graph", self.zoom_graph(tile, graph_change())?),
            DeckKind::Rack => match self.zoom_patchbay(project, tile, graph_change()) {
                Some(scale) => percent("Patchbay", scale),
                None if tile.is_none_or(|id| id == self.layout().focus()) => ZOOM_TARGETS.into(),
                None => return None,
            },
            DeckKind::Mixer => percent(deck.lens_name(), self.zoom_mixer(tile, change)?),
            DeckKind::Bank => percent(deck.lens_name(), self.zoom_bank(tile, change)?),
            DeckKind::Macros => percent(deck.lens_name(), self.zoom_macros(tile, change)?),
            DeckKind::Take
            | DeckKind::Midi
            | DeckKind::Output
            | DeckKind::Orbit
            | DeckKind::Effect => ZOOM_TARGETS.into(),
        };
        Some(label)
    }
}

impl layout::DeckState {
    pub(crate) fn page_for_material(
        &self,
        length: usize,
        visible: usize,
        page: cadence_core::follow::FollowPage,
        focused: bool,
        pinned: bool,
        active: bool,
    ) -> cadence_core::follow::FollowPage {
        use cadence_core::follow::{FollowPage, PageOrigin};
        let local = if focused {
            !active && self.pattern_free_pan
        } else {
            pinned || !active
        };
        if !local {
            return page;
        }
        let start = self.pattern_step_scroll.min(length.saturating_sub(visible));
        FollowPage {
            start,
            count: visible.min(length.saturating_sub(start)),
            anchor: None,
            origin: PageOrigin::Editing,
        }
    }
}
