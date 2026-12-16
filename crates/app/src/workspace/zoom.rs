//! Shared scale and framing policy for keyboard, pointer and palette navigation.
use crate::{
    layout::{self, DeckKind, TileId},
    pointer::TimeAnchor,
    state, App, EditScope,
};
use cadence_core::material::Id;

pub const WHEEL_ZOOM_BASE_FACTOR: f32 = 1.15;
const KEYBOARD_ZOOM_FACTOR: f32 = 1.25;
const SAMPLE_KEYBOARD_FACTOR: f32 = 1.5;
const ZOOM_TARGETS: &str =
    "Zoom applies to Arrange, Pattern, Sample, Graph, Mixer, Bank, Macros, or Patchbay";

#[derive(Debug, Clone, Copy)]
pub(super) enum Zoom {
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

    pub(super) fn apply(&mut self, change: ListZoomChange) -> f32 {
        // Smallest labels and single-line controls must still fit their cards.
        const MIN: f32 = 0.8;
        const MAX: f32 = 2.5;
        match change {
            ListZoomChange::Horizontal(Zoom::Fit | Zoom::Reset) => {
                *self = Self::default();
                self.horizontal
            }
            ListZoomChange::Horizontal(change) => {
                self.horizontal = state::scaled_zoom(
                    self.horizontal,
                    change.factor(KEYBOARD_ZOOM_FACTOR),
                    MIN,
                    MAX,
                );
                self.horizontal
            }
            ListZoomChange::Vertical(factor) => {
                self.vertical = state::scaled_zoom(self.vertical, factor, MIN, MAX);
                self.vertical
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ListZoomChange {
    Horizontal(Zoom),
    Vertical(f32),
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
    pub(crate) fn visible_bars(&self, bars: usize, limit: usize) -> usize {
        Span::score(bars, limit).visible(self.zoom)
    }

    pub(crate) fn effective_zoom(bars: usize, visible: usize) -> f32 {
        bars.clamp(1, Span::SCORE_BARS) as f32 / visible.max(1) as f32
    }
}

impl App {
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
        self.workspace
            .score_state()
            .visible_bars(self.project().bars.get(), self.arrange_max_visible_bars())
    }

    /// Zoom after rounding the visible span to whole bars.
    pub fn arrange_effective_zoom(&self) -> f32 {
        layout::ScoreLensState::effective_zoom(
            self.project().bars.get(),
            self.arrange_visible_bars(),
        )
    }

    /// The Material Rack can display one step through the full authored span.
    /// The default viewport shows one bar with at least 16 steps when available.
    pub fn pattern_visible_steps(&self, length: usize) -> usize {
        self.pattern_visible_steps_for_zoom(length, self.workspace.pattern_state().pattern_zoom())
    }

    pub(crate) fn material_meter(
        &self,
        occurrence: Option<layout::MaterialOccurrence>,
    ) -> cadence_core::music::TimeSignature {
        let Some(at) = occurrence else {
            return self.editing_time_signature();
        };
        let project = self.project();
        let step = u64::from(at.song_step);
        if let Some(block) = project.block(at.placement, at.visit) {
            if let Some(placement) = block.as_play() {
                let owner = project.conductor_owner(step, placement.context, block.home.instance());
                return project.time_signature_for(step, owner);
            }
        }
        project.time_signature_at(step)
    }

    fn pattern_span(&self, length: usize) -> Span {
        let meter = self.material_meter(self.workspace.material_state().occurrence);
        Span::pattern(length, meter.steps_per_bar())
    }

    pub(crate) fn pattern_window(length: usize, bar_steps: usize, zoom: f32) -> (usize, f32) {
        let span = Span::pattern(length, bar_steps);
        let visible = span.visible(zoom);
        (visible, span.base as f32 / visible as f32)
    }

    pub(crate) fn fit_mixer(&mut self, tile: TileId) {
        self.change_zoom(DeckKind::Mixer, Some(tile), Zoom::Fit);
    }

    pub(crate) fn fit_time_view(&mut self, deck: DeckKind) {
        self.change_zoom(deck, None, Zoom::Fit);
    }

    pub fn pattern_visible_steps_for_zoom(&self, length: usize, raw_zoom: f32) -> usize {
        self.pattern_span(length).visible(raw_zoom)
    }

    pub fn pattern_effective_zoom(&self, length: usize) -> f32 {
        self.pattern_span(length).base as f32 / self.pattern_visible_steps(length) as f32
    }

    pub fn zoom_view(&mut self, direction: i8) {
        if let Some(kind) = self.focused_deck_kind() {
            self.change_zoom(kind, None, if direction > 0 { Zoom::In } else { Zoom::Out });
        }
    }

    pub fn zoom_view_reset(&mut self) {
        if let Some(kind) = self.focused_deck_kind() {
            self.reset_deck_zoom(kind);
        }
    }

    pub fn reset_deck_zoom(&mut self, deck: DeckKind) {
        self.reset_zoom_at(deck, None);
    }

    pub(crate) fn reset_zoom_at(&mut self, deck: DeckKind, tile: Option<TileId>) {
        self.change_zoom(deck, tile, Zoom::Reset);
    }

    pub(crate) fn pattern_viewport_context(
        &self,
        tile: Option<layout::TileId>,
    ) -> (Option<Id>, EditScope, usize) {
        let deck = self.workspace.lens_at(layout::DeckKind::Pattern, tile);
        let node = deck
            .and_then(|d| match d.target {
                layout::Target::Node(id) => Some(id),
                _ => None,
            })
            .or_else(|| self.selected_node());
        let scope = self
            .workspace
            .pattern_at(tile)
            .material
            .edit_scope
            .local_placement()
            .map_or(EditScope::Definition, EditScope::Placement);
        (node, scope, self.length_of(node, scope).max(1))
    }

    /// Multiply horizontal zoom on a scalable deck
    /// by `factor`, clamping to the deck's valid zoom bounds and updating status.
    pub fn zoom_deck_horizontal(&mut self, deck: DeckKind, factor: f32) {
        self.zoom_horizontal_at(deck, None, factor, None);
    }

    pub(crate) fn zoom_horizontal_at(
        &mut self,
        deck: DeckKind,
        tile: Option<layout::TileId>,
        factor: f32,
        anchor: Option<TimeAnchor>,
    ) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        self.change_zoom(deck, tile, Zoom::Scale(factor, anchor));
    }

    fn change_zoom(&mut self, deck: DeckKind, tile: Option<TileId>, change: Zoom) {
        let reset = matches!(change, Zoom::Fit | Zoom::Reset);
        match deck {
            DeckKind::Arrange => {
                let song_bars = self.project().bars.get();
                let span = Span::score(song_bars, self.arrange_max_visible_bars());
                let mode = self.follow_mode();
                let clock = self.playback_clock(self.session.transport().step);
                let Some(viewport) = self.workspace.score_at_mut(tile) else {
                    return;
                };
                viewport.zoom = span.apply(viewport.zoom, change);
                if reset {
                    viewport.v_zoom = 1.0;
                }
                viewport.page_steps = None;
                let visible = span.visible(viewport.zoom);
                viewport.viewport_start_step = viewport
                    .page(self.doc.project(), mode, clock, visible)
                    .start;
                let pct = layout::ScoreLensState::effective_zoom(song_bars, visible) * 100.;
                let unit = if visible == 1 { "bar" } else { "bars" };
                self.feedback.show(zoom_label(
                    "Score",
                    pct,
                    visible,
                    unit,
                    (visible == song_bars).then_some("song"),
                ));
            }
            DeckKind::Pattern => {
                if let Some(zoom) = self
                    .workspace
                    .material_viewport_mut(tile)
                    .and_then(|state| state.material.zoom_patchbay(change.into()))
                {
                    self.feedback
                        .show(format!("Patchbay horizontal zoom {:.0}%", zoom * 100.0));
                    return;
                }
                let length = self.pattern_viewport_context(tile).2;
                let occurrence = self.workspace.pattern_at(tile).material.occurrence;
                let meter = self.material_meter(occurrence);
                let span = Span::pattern(length, meter.steps_per_bar());
                let following = self.session.follow().active();
                let Some(viewport) = self.workspace.material_viewport_mut(tile) else {
                    return;
                };
                let zoom = span.apply(viewport.pattern_zoom(), change);
                let visible = span.visible(zoom);
                viewport.set_pattern_zoom(zoom);
                if reset {
                    viewport.set_pattern_v_zoom(1.0);
                    viewport.pattern_pitch_scroll = 0;
                    viewport.pattern_free_pan = false;
                    viewport.pattern_step_scroll = (viewport.position.step() / visible * visible)
                        .min(length.saturating_sub(visible));
                    viewport.position.clear_pitch_lock();
                } else if let Zoom::Scale(_, Some(anchor)) = change {
                    if !following {
                        viewport.pattern_step_scroll = anchor.origin(visible, length);
                        viewport.pattern_free_pan = true;
                    }
                } else {
                    viewport.pattern_step_scroll = viewport
                        .pattern_step_scroll
                        .min(length.saturating_sub(visible));
                }
                let pct = 100.0 * span.base as f32 / visible as f32;
                let unit = if visible == 1 { "step" } else { "steps" };
                self.feedback.show(zoom_label(
                    "Material Rack",
                    pct,
                    visible,
                    unit,
                    (visible == length).then_some("pattern"),
                ));
            }
            DeckKind::Sample => {
                let frames = self
                    .sample_target_at(tile)
                    .and_then(|(rack, zone, module)| self.loaded_sample_for(rack, zone, module))
                    .map_or(0, |sample| sample.frames);
                let change = if reset {
                    super::SampleZoom::Fit
                } else {
                    super::SampleZoom::Scale {
                        factor: change.factor(SAMPLE_KEYBOARD_FACTOR),
                        frames,
                    }
                };
                if let Some(zoom) = self.workspace.zoom_sample(tile, change) {
                    self.feedback.show(format!("Sample zoom {zoom:.1}×"));
                }
            }
            DeckKind::Graph => {
                if let Some(zoom) = self.workspace.zoom_graph(tile, change.into()) {
                    self.feedback
                        .show(format!("Graph horizontal zoom {:.0}%", zoom * 100.0));
                }
            }
            DeckKind::Rack => {
                if let Some(zoom) =
                    self.workspace
                        .zoom_patchbay(self.doc.project(), tile, change.into())
                {
                    self.feedback
                        .show(format!("Patchbay horizontal zoom {:.0}%", zoom * 100.0));
                } else if tile.is_none() {
                    self.feedback.show(ZOOM_TARGETS.into());
                }
            }
            DeckKind::Mixer | DeckKind::Bank | DeckKind::Macros => {
                self.zoom_list(deck, tile, ListZoomChange::Horizontal(change))
            }
            _ => self.feedback.show(ZOOM_TARGETS.into()),
        }
    }

    fn zoom_list(&mut self, deck: DeckKind, tile: Option<TileId>, change: ListZoomChange) {
        let next = match deck {
            DeckKind::Mixer => self.workspace.zoom_mixer(tile, change),
            DeckKind::Bank => self.workspace.zoom_bank(tile, change),
            DeckKind::Macros => self.workspace.zoom_macros(tile, change),
            _ => return,
        };
        if let Some(next) = next {
            let axis = match change {
                ListZoomChange::Horizontal(_) => "horizontal",
                ListZoomChange::Vertical(_) => "vertical",
            };
            self.feedback.show(format!(
                "{} {axis} zoom {:.0}%",
                deck.lens_name(),
                next * 100.0
            ));
        }
    }

    /// Multiply vertical zoom on a scalable deck
    /// by `factor`, clamping cleanly to the deck's valid vertical range and updating status.
    pub fn zoom_deck_vertical(&mut self, deck: DeckKind, factor: f32) {
        self.zoom_vertical_at(deck, None, factor);
    }

    pub(crate) fn zoom_vertical_at(
        &mut self,
        deck: DeckKind,
        tile: Option<layout::TileId>,
        factor: f32,
    ) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        match deck {
            DeckKind::Arrange => {
                let Some(viewport) = self.workspace.score_at_mut(tile) else {
                    return;
                };
                let next = state::scaled_zoom(
                    viewport.v_zoom,
                    factor,
                    state::ARRANGE_V_ZOOM_MIN,
                    state::ARRANGE_V_ZOOM_MAX,
                );
                viewport.v_zoom = next;
                self.feedback
                    .show(format!("Score vertical zoom {:.0}%", next * 100.0));
            }
            DeckKind::Pattern => {
                if let Some(zoom) = self
                    .workspace
                    .material_viewport_mut(tile)
                    .and_then(|state| {
                        state
                            .material
                            .zoom_patchbay(super::GraphZoom::Vertical(factor))
                    })
                {
                    self.feedback
                        .show(format!("Patchbay vertical zoom {:.0}%", zoom * 100.0));
                    return;
                }
                let next = state::scaled_zoom(
                    self.workspace.pattern_at(tile).pattern_v_zoom(),
                    factor,
                    state::PATTERN_V_ZOOM_MIN,
                    state::PATTERN_V_ZOOM_MAX,
                );
                let Some(viewport) = self.workspace.material_viewport_mut(tile) else {
                    return;
                };
                viewport.set_pattern_v_zoom(next);
                if (next - 1.0).abs() <= 1e-4 {
                    viewport.pattern_pitch_scroll = 0;
                    viewport.position.clear_pitch_lock();
                }
                self.feedback
                    .show(format!("Material Rack vertical zoom {:.0}%", next * 100.0));
            }
            DeckKind::Sample => {
                if let Some(next) = self
                    .workspace
                    .zoom_sample(tile, super::SampleZoom::Amplitude(factor))
                {
                    self.feedback
                        .show(format!("Sample amplitude zoom {next:.2}×"));
                }
            }
            DeckKind::Graph => {
                if let Some(zoom) = self
                    .workspace
                    .zoom_graph(tile, super::GraphZoom::Vertical(factor))
                {
                    self.feedback
                        .show(format!("Graph vertical zoom {:.0}%", zoom * 100.0));
                }
            }
            DeckKind::Rack => {
                if let Some(zoom) = self.workspace.zoom_patchbay(
                    self.doc.project(),
                    tile,
                    super::GraphZoom::Vertical(factor),
                ) {
                    self.feedback
                        .show(format!("Patchbay vertical zoom {:.0}%", zoom * 100.0));
                }
            }
            DeckKind::Mixer | DeckKind::Bank | DeckKind::Macros => {
                self.zoom_list(deck, tile, ListZoomChange::Vertical(factor))
            }
            _ => self.feedback.show(ZOOM_TARGETS.into()),
        }
    }
}
